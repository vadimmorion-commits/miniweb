//! Список «⋯»: меню Windows, нарисованное нами — значки и подписи на фоне темы. Отдельного окна с
//! веб-страницей ради него не создаётся: открывается сразу и памяти не держит.
use std::cell::RefCell;
use windows::core::{w, PCSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, RECT, SIZE};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODS_DISABLED, ODS_GRAYED, ODS_SELECTED, ODT_MENU};
use windows::Win32::UI::HiDpi::SystemParametersInfoForDpi;
use windows::Win32::UI::WindowsAndMessaging::*;

pub struct Row {
    pub title: Vec<u16>,
    /// Непрозрачность значка, `side`×`side` точек; пусто — пункт без значка.
    pub mask: Vec<u8>,
    pub on: bool,
}

pub struct Look {
    pub surface: [u8; 3],
    pub field: [u8; 3],
    pub text: [u8; 3],
    pub dark: bool,
}

struct Menu {
    rows: Vec<Row>,
    look: Look,
    side: i32,
    dpi: u32,
    /// Масштаб оболочки, проценты: поверх масштаба Windows.
    scale: i32,
    touch: bool,
    font: HFONT,
    back: HBRUSH,
}

impl Menu {
    /// Размер из макета (при 96 точках на дюйм и масштабе 100 %) в точки экрана.
    fn px(&self, v: i32) -> i32 {
        v * self.dpi as i32 * self.scale / (96 * 100)
    }

    fn row_height(&self) -> i32 {
        // Под палец строка своей высоты: увеличенная ещё раз, она стала бы огромной.
        if self.touch { 44 * self.dpi as i32 / 96 } else { self.px(36) }
    }
}

thread_local! {
    // Отдельно от `App`: пока меню открыто, она занята, а рисовать пункты всё равно надо.
    static OPEN: RefCell<Option<Menu>> = const { RefCell::new(None) };
}

fn color([r, g, b]: [u8; 3]) -> COLORREF {
    COLORREF(u32::from_le_bytes([r, g, b, 0]))
}

fn mix(from: [u8; 3], to: [u8; 3], part: u8) -> [u8; 3] {
    std::array::from_fn(|i| ((u32::from(from[i]) * (255 - u32::from(part)) + u32::from(to[i]) * u32::from(part)) / 255) as u8)
}

/// Тёмная или светлая рамка меню. Своего способа у Windows нет, только номера в uxtheme (с 1903);
/// не нашлись — рамка останется обычной.
unsafe fn dark_menus(dark: bool) {
    let Ok(dll) = LoadLibraryW(w!("uxtheme.dll")) else { return };
    if let Some(set) = GetProcAddress(dll, PCSTR(135 as *const u8)) {
        let set: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(set);
        set(if dark { 2 } else { 3 });
    }
    if let Some(flush) = GetProcAddress(dll, PCSTR(136 as *const u8)) {
        let flush: unsafe extern "system" fn() = std::mem::transmute(flush);
        flush();
    }
}

/// Готовит пустое меню и наполняет его; после показа зовут `close`.
pub unsafe fn fill(menu: HMENU, rows: Vec<Row>, look: Look, side: i32, dpi: u32, (scale, touch): (i32, bool), off: &[bool]) {
    close();
    dark_menus(look.dark);
    let mut metrics = NONCLIENTMETRICSW { cbSize: std::mem::size_of::<NONCLIENTMETRICSW>() as u32, ..Default::default() };
    let _ = SystemParametersInfoForDpi(SPI_GETNONCLIENTMETRICS.0, metrics.cbSize, Some(&mut metrics as *mut _ as _), 0, dpi);
    metrics.lfMenuFont.lfHeight = metrics.lfMenuFont.lfHeight * scale / 100;
    let font = CreateFontIndirectW(&metrics.lfMenuFont);
    let back = CreateSolidBrush(color(look.surface));
    let info = MENUINFO { cbSize: std::mem::size_of::<MENUINFO>() as u32, fMask: MIM_BACKGROUND | MIM_STYLE, dwStyle: MNS_NOCHECK, hbrBack: back, ..Default::default() };
    let _ = SetMenuInfo(menu, &info);
    for i in 0..rows.len() {
        let flags = if off.get(i) == Some(&true) { MF_OWNERDRAW | MF_GRAYED } else { MF_OWNERDRAW };
        // Вместо текста меню хранит номер строки: по нему она и рисуется.
        let _ = AppendMenuW(menu, flags, i + 1, windows::core::PCWSTR(i as *const u16));
    }
    OPEN.set(Some(Menu { rows, look, side, dpi, scale, touch, font, back }));
}

pub unsafe fn close() {
    if let Some(menu) = OPEN.take() {
        let _ = DeleteObject(menu.font.into());
        let _ = DeleteObject(menu.back.into());
    }
}

pub unsafe fn measure(hwnd: HWND, l: LPARAM) -> bool {
    let item = &mut *(l.0 as *mut MEASUREITEMSTRUCT);
    OPEN.with_borrow(|open| {
        let Some(menu) = open.as_ref().filter(|_| item.CtlType == ODT_MENU) else { return false };
        let Some(row) = menu.rows.get(item.itemData) else { return false };
        let dc = GetDC(Some(hwnd));
        let old = SelectObject(dc, menu.font.into());
        let mut size = SIZE::default();
        let _ = GetTextExtentPoint32W(dc, &row.title, &mut size);
        SelectObject(dc, old);
        ReleaseDC(Some(hwnd), dc);
        item.itemWidth = (menu.px(12) + menu.side + menu.px(12) + size.cx + menu.px(16)) as u32;
        item.itemHeight = menu.row_height() as u32;
        true
    })
}

pub unsafe fn draw(l: LPARAM) -> bool {
    let item = &*(l.0 as *const DRAWITEMSTRUCT);
    OPEN.with_borrow(|open| {
        let Some(menu) = open.as_ref().filter(|_| item.CtlType == ODT_MENU) else { return false };
        let Some(row) = menu.rows.get(item.itemData) else { return false };
        let off = item.itemState.0 & (ODS_DISABLED.0 | ODS_GRAYED.0) != 0;
        let marked = row.on || (!off && item.itemState.0 & ODS_SELECTED.0 != 0);
        let back = if marked { menu.look.field } else { menu.look.surface };
        let ink = if off { mix(menu.look.surface, menu.look.text, 110) } else { menu.look.text };
        let (dc, r) = (item.hDC, item.rcItem);
        let brush = CreateSolidBrush(color(back));
        FillRect(dc, &r, brush);
        let _ = DeleteObject(brush.into());
        if marked {
            let bar = CreateSolidBrush(color(menu.look.text));
            FillRect(dc, &RECT { right: r.left + 2 * menu.dpi as i32 / 96, ..r }, bar);
            let _ = DeleteObject(bar.into());
        }
        let side = menu.side;
        if row.mask.len() == (side * side) as usize {
            let dots: Vec<u8> = row.mask.iter().flat_map(|&a| {
                let [r, g, b] = mix(back, ink, a);
                [b, g, r, 0]
            }).collect();
            let info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: side, biHeight: -side, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
            let y = r.top + (r.bottom - r.top - side) / 2;
            SetDIBitsToDevice(dc, r.left + menu.px(12), y, side as u32, side as u32, 0, 0, 0, side as u32, dots.as_ptr().cast(), &info, DIB_RGB_COLORS);
        }
        let old = SelectObject(dc, menu.font.into());
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, color(ink));
        let mut text = row.title.clone();
        let mut place = RECT { left: r.left + menu.px(12) + side + menu.px(12), ..r };
        DrawTextW(dc, &mut text, &mut place, DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX);
        SelectObject(dc, old);
        true
    })
}
