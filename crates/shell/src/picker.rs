//! Окно Windows «выбрать папку». Живёт в своём потоке, чтобы не останавливать браузер.
use crate::app::App;
use crate::WM_PICKED;
use std::path::Path;
use std::sync::mpsc::{channel, Receiver};
use windows::core::HSTRING;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, SIGDN_FILESYSPATH};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

#[derive(Clone, Copy)]
pub enum Folder {
    Downloads,
    Sync,
}

pub type Picking = Receiver<(Folder, Option<String>)>;

/// `None`: закрыли без выбора.
unsafe fn ask(owner: HWND, start: &str) -> Option<String> {
    let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
    dialog.SetOptions(dialog.GetOptions().ok()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
    if Path::new(start).is_dir() {
        if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(start), None) {
            let _ = dialog.SetFolder(&item);
        }
    }
    dialog.Show(Some(owner)).ok()?;
    let name = dialog.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
    let path = name.to_string().ok();
    CoTaskMemFree(Some(name.0 as _));
    path
}

impl App {
    pub(crate) fn pick_folder(&mut self, what: Folder, start: String) {
        // Одно окно за раз; скрытому окну проверок показывать негде.
        if self.hidden || self.picking.is_some() {
            return;
        }
        let (tx, rx) = channel();
        self.picking = Some(rx);
        let main = self.main.0 as isize;
        std::thread::spawn(move || unsafe {
            let owner = HWND(main as _);
            let ready = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
            let path = ask(owner, &start);
            if ready {
                CoUninitialize();
            }
            let _ = tx.send((what, path));
            let _ = PostMessageW(Some(owner), WM_PICKED, WPARAM(0), LPARAM(0));
        });
    }

    pub(crate) fn folder_picked(&mut self) {
        let Some((what, path)) = self.picking.as_ref().and_then(|p| p.try_recv().ok()) else { return };
        self.picking = None;
        if let Some(path) = path {
            match what {
                Folder::Downloads => self.set_download_dir(&path),
                Folder::Sync => {
                    self.sync.picked = path;
                    self.sync.picks += 1;
                }
            }
            self.ui_changed = true;
        }
    }
}
