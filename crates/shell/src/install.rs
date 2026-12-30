//! Установка для текущего пользователя, без прав администратора: копия exe, ярлык в «Пуске», запись для
//! удаления и регистрация браузером. Всё только по нажатию человека; его данные не трогаются.
use miniweb_core::launch::LINK;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use windows::core::{w, Interface, HSTRING, PCWSTR};
use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Registry::{RegDeleteKeyValueW, RegDeleteTreeW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_DWORD, REG_SZ, RRF_RT_REG_SZ};
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::UI::Shell::{IShellLinkW, SHChangeNotify, ShellExecuteW, ShellLink, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const UNINSTALL: &str = r"Microsoft\Windows\CurrentVersion\Uninstall\miniweb";

/// Папка программ самой Windows: по короткому имени могла бы запуститься подложенная.
pub fn system_dir() -> PathBuf {
    let mut path = [0u16; 260];
    let len = unsafe { GetSystemDirectoryW(Some(&mut path)) } as usize;
    match path.get(..len) {
        Some(path) if len > 0 => PathBuf::from(String::from_utf16_lossy(path)),
        _ => PathBuf::from(r"C:\Windows\System32"),
    }
}

/// Куда ставить. `--install-root=` и `--registry-root=` вместе уводят всё в сторону: для проверок.
pub struct Places {
    folder: PathBuf,
    menu: PathBuf,
    /// Раздел в HKCU вместо `Software`.
    registry: String,
    /// Подменённые пути из командной строки: удаление должно получить их же.
    overrides: Vec<String>,
}

impl Places {
    pub fn new() -> Option<Places> {
        let args: Vec<String> = crate::launch().switches.into_iter().filter(|a| a.starts_with("--install-root=") || a.starts_with("--registry-root=")).collect();
        let value = |name: &str| args.iter().find_map(|a| a.strip_prefix(name)).map(str::to_string);
        let (folder, menu, registry) = match (value("--install-root="), value("--registry-root=")) {
            (None, None) => {
                let local = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
                let roaming = PathBuf::from(std::env::var_os("APPDATA")?);
                (local.join("Programs"), roaming.join(r"Microsoft\Windows\Start Menu\Programs"), "Software".to_string())
            }
            (Some(root), Some(registry)) => (Path::new(&root).join("Programs"), Path::new(&root).join("menu"), registry),
            // Одна подмена без другой задела бы настоящее.
            _ => return None,
        };
        Some(Places { folder: folder.join("miniweb"), menu, registry, overrides: args })
    }

    pub fn exe(&self) -> PathBuf {
        self.folder.join("miniweb.exe")
    }

    fn link(&self) -> PathBuf {
        self.menu.join("miniweb.lnk")
    }

    /// Запущена установленная копия.
    pub fn running_installed(&self) -> bool {
        let real = |p: &Path| std::fs::canonicalize(p).ok();
        std::env::current_exe().ok().and_then(|me| real(&me)).is_some_and(|me| real(&self.exe()) == Some(me))
    }

    /// Прежняя копия, отодвинутая при обновлении.
    pub fn tidy(&self) {
        let _ = std::fs::remove_file(self.exe().with_extension("old.exe"));
    }

    /// После обновления в реестре должны стоять новая версия и нынешние команды. Лишний раз не пишем,
    /// а снятую запись не возвращаем.
    pub fn refresh(&self) {
        let version = self.get(UNINSTALL, "DisplayVersion");
        let command = self.get(r"Classes\miniwebURL\shell\open\command", "");
        if version.is_some() && (version.as_deref() != Some(env!("CARGO_PKG_VERSION")) || command != Some(self.open_command())) {
            let _ = self.register();
        }
    }

    /// Чем Windows открывает ссылку или файл: см. `launch::LINK`.
    fn open_command(&self) -> String {
        format!("\"{}\" {LINK} \"%1\"", self.exe().display())
    }

    fn copy_self(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.folder)?;
        if self.running_installed() {
            return Ok(());
        }
        let (exe, old) = (self.exe(), self.exe().with_extension("old.exe"));
        // Работающую копию переписать нельзя, но можно отодвинуть.
        self.tidy();
        if exe.exists() {
            std::fs::rename(&exe, &old)?;
        }
        std::fs::copy(std::env::current_exe()?, &exe).map(|_| ()).inspect_err(|_| {
            let _ = std::fs::rename(&old, &exe);
        })
    }

    pub fn install(&self) -> Result<(), String> {
        self.copy_self().map_err(|e| format!("Не удалось скопировать программу: {e}"))?;
        self.register().map_err(|e| format!("Не удалось записать в реестр: {e}"))?;
        self.shortcut().map_err(|e| format!("Не удалось создать ярлык: {e}"))?;
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
        Ok(())
    }

    fn set(&self, key: &str, name: &str, value: &str) -> windows::core::Result<()> {
        let data: Vec<u16> = value.encode_utf16().chain([0]).collect();
        let key = HSTRING::from(format!(r"{}\{key}", self.registry));
        unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &key, &HSTRING::from(name), REG_SZ.0, Some(data.as_ptr() as _), (data.len() * 2) as u32) }.ok()
    }

    fn get(&self, key: &str, name: &str) -> Option<String> {
        let key = HSTRING::from(format!(r"{}\{key}", self.registry));
        let mut data = [0u16; 1024];
        let mut size = std::mem::size_of_val(&data) as u32;
        unsafe { RegGetValueW(HKEY_CURRENT_USER, &key, &HSTRING::from(name), RRF_RT_REG_SZ, None, Some(data.as_mut_ptr() as _), Some(&mut size)) }.ok().ok()?;
        // Размер — вместе с завершающим нулём.
        Some(String::from_utf16_lossy(&data[..(size as usize / 2).saturating_sub(1)]))
    }

    fn set_number(&self, key: &str, name: &str, value: u32) -> windows::core::Result<()> {
        let key = HSTRING::from(format!(r"{}\{key}", self.registry));
        unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &key, &HSTRING::from(name), REG_DWORD.0, Some(&value as *const u32 as _), 4) }.ok()
    }

    fn register(&self) -> windows::core::Result<()> {
        let exe = self.exe().display().to_string();
        let icon = format!("\"{exe}\",0");
        let open = self.open_command();
        for (class, title) in [("miniwebHTML", "Страница miniweb"), ("miniwebURL", "Ссылка miniweb")] {
            self.set(&format!(r"Classes\{class}"), "", title)?;
            self.set(&format!(r"Classes\{class}\DefaultIcon"), "", &icon)?;
            self.set(&format!(r"Classes\{class}\shell\open\command"), "", &open)?;
        }
        self.set(r"Classes\miniwebURL", "URL Protocol", "")?;

        let client = r"Clients\StartMenuInternet\miniweb";
        self.set(client, "", "miniweb")?;
        self.set(&format!(r"{client}\DefaultIcon"), "", &icon)?;
        self.set(&format!(r"{client}\shell\open\command"), "", &format!("\"{exe}\""))?;
        let can = format!(r"{client}\Capabilities");
        self.set(&can, "ApplicationName", "miniweb")?;
        self.set(&can, "ApplicationDescription", "Лёгкий браузер")?;
        self.set(&can, "ApplicationIcon", &icon)?;
        self.set(&format!(r"{can}\StartMenu"), "StartMenuInternet", "miniweb")?;
        for scheme in ["http", "https"] {
            self.set(&format!(r"{can}\URLAssociations"), scheme, "miniwebURL")?;
        }
        for kind in [".htm", ".html", ".shtml", ".xht", ".xhtml"] {
            self.set(&format!(r"{can}\FileAssociations"), kind, "miniwebHTML")?;
        }
        self.set("RegisteredApplications", "miniweb", &format!(r"{}\{can}", self.registry))?;

        let entry = UNINSTALL;
        let remove = self.overrides.iter().fold(format!("\"{exe}\" --uninstall"), |all, a| format!("{all} \"{a}\""));
        for (name, value) in [
            ("DisplayName", "miniweb"),
            ("DisplayVersion", env!("CARGO_PKG_VERSION")),
            ("Publisher", "vadimmorion-commits"),
            ("DisplayIcon", icon.as_str()),
            ("InstallLocation", &self.folder.display().to_string()),
            ("UninstallString", &remove),
        ] {
            self.set(entry, name, value)?;
        }
        self.set_number(entry, "NoModify", 1)?;
        self.set_number(entry, "NoRepair", 1)?;
        self.set_number(entry, "EstimatedSize", std::fs::metadata(self.exe()).map_or(0, |m| (m.len() / 1024) as u32))
    }

    fn shortcut(&self) -> windows::core::Result<()> {
        let exe = HSTRING::from(self.exe().as_os_str());
        std::fs::create_dir_all(&self.menu).map_err(|_| windows::core::Error::from_thread())?;
        unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.SetPath(&exe)?;
            link.SetWorkingDirectory(&HSTRING::from(self.folder.as_os_str()))?;
            link.SetDescription(w!("Лёгкий браузер"))?;
            link.cast::<IPersistFile>()?.Save(&HSTRING::from(self.link().as_os_str()), true)
        }
    }

    /// Убирает ярлык и записи в реестре. Данные пользователя (избранное, пароли, настройки) остаются.
    pub fn uninstall(&self) {
        for key in [r"Classes\miniwebHTML", r"Classes\miniwebURL", r"Clients\StartMenuInternet\miniweb", UNINSTALL] {
            let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(format!(r"{}\{key}", self.registry))) };
        }
        let apps = HSTRING::from(format!(r"{}\RegisteredApplications", self.registry));
        let _ = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &apps, w!("miniweb")) };
        let _ = std::fs::remove_file(self.link());
        self.tidy();
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
    }

    /// Сами себя удалить не можем: это сделает командная строка. Вызывать последним, перед самым выходом.
    pub fn remove_program(&self) {
        let script = format!("/d /c ping -n 3 127.0.0.1 >nul & del /f /q \"{}\" & rmdir \"{}\"", self.exe().display(), self.folder.display());
        // `ping` ищется сначала в текущей папке: она должна быть системной, а не общей для всех временной.
        let system = system_dir();
        let _ = std::process::Command::new(system.join("cmd.exe")).raw_arg(script).current_dir(system).creation_flags(CREATE_NO_WINDOW).spawn();
    }

    /// Выбрать браузер по умолчанию Windows разрешает только самому человеку: открываем нужную страницу.
    /// С подменёнными путями настоящие настройки не открываем.
    pub fn open_default_apps(&self) {
        if self.overrides.is_empty() {
            unsafe {
                ShellExecuteW(None, w!("open"), w!("ms-settings:defaultapps?registeredAppUser=miniweb"), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
            }
        }
    }
}
