//! Всё, что связано с секретами и Windows: шифрование, проверка личности, буфер обмена, заполнение формы.
use windows::core::{factory, w, HSTRING};
use windows::Security::Credentials::UI::{UserConsentVerificationResult, UserConsentVerifier};
use windows::Win32::Foundation::{GlobalFree, LocalFree, HANDLE, HLOCAL, HWND, LPARAM, WPARAM};
use windows::Win32::Security::Cryptography::{
    BCryptDeriveKeyPBKDF2, BCryptGenRandom, CryptProtectData, CryptUnprotectData, BCRYPT_HMAC_SHA256_ALG_HANDLE, BCRYPT_USE_SYSTEM_PREFERRED_RNG,
    CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, GetClipboardSequenceNumber, OpenClipboard, RegisterClipboardFormatW, SetClipboardData};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::System::WinRT::IUserConsentVerifierInterop;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows_future::IAsyncOperation;

/// Добавка к ключу Windows: чужая программа не расшифрует запись, просто передав её в DPAPI.
const ENTROPY: &[u8] = b"miniweb.passwords.v1";

/// `key` из мастер-пароля: без него запись не расшифрует и сама учётная запись Windows.
fn crypt(data: &[u8], protect: bool, key: Option<&Key>) -> Option<Vec<u8>> {
    let blob = |b: &[u8]| CRYPT_INTEGER_BLOB { cbData: b.len() as u32, pbData: b.as_ptr() as *mut u8 };
    let extra = [ENTROPY, key.map_or(&[][..], |k| &k[..])].concat();
    let (input, entropy) = (blob(data), blob(&extra));
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe {
        if protect {
            CryptProtectData(&input, None, Some(&entropy), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).ok()?;
        } else {
            CryptUnprotectData(&input, None, Some(&entropy), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).ok()?;
        }
        let result = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(out.pbData as _)));
        Some(result)
    }
}

/// Отпечаток мастер-пароля: PBKDF2-SHA256.
fn derive(password: &str, salt: &[u8]) -> Option<[u8; 32]> {
    let mut hash = [0u8; 32];
    unsafe { BCryptDeriveKeyPBKDF2(BCRYPT_HMAC_SHA256_ALG_HANDLE, Some(password.as_bytes()), Some(salt), 600_000, &mut hash, 0).ok().ok()? };
    Some(hash)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok()).collect()
}

/// Что сохранить для проверки нового мастер-пароля: соль и отпечаток.
pub fn seal_master(password: &str) -> Option<String> {
    let mut salt = [0u8; 16];
    unsafe { BCryptGenRandom(None, &mut salt, BCRYPT_USE_SYSTEM_PREFERRED_RNG).ok().ok()? };
    seal(&format!("{}:{}", hex(&salt), hex(&derive(password, &salt)?)))
}

/// Отпечаток хранится под DPAPI: по одной копии файла базы пароль не подобрать.
pub fn seal(verifier: &str) -> Option<String> {
    Some(format!("v2:{}", hex(&protect(verifier, None)?)))
}

pub fn check_master(stored: &str, password: &str) -> bool {
    // Старая запись без DPAPI начинается сразу с соли.
    let opened = stored.strip_prefix("v2:").map(|s| unprotect(&unhex(s)?, None));
    let stored = match &opened {
        Some(Some(text)) => text.as_str(),
        Some(None) => return false,
        None => stored,
    };
    let check = || Some(derive(password, &unhex(stored.split_once(':')?.0)?)?.to_vec() == unhex(stored.split_once(':')?.1)?);
    check() == Some(true)
}

pub fn protect(password: &str, key: Option<&Key>) -> Option<Vec<u8>> {
    crypt(password.as_bytes(), true, key)
}

pub fn unprotect(secret: &[u8], key: Option<&Key>) -> Option<String> {
    String::from_utf8(crypt(secret, false, key)?).ok()
}

pub type Key = [u8; 32];

/// Новая случайная соль в виде строки.
pub fn salt() -> Option<String> {
    let mut salt = [0u8; 16];
    unsafe { BCryptGenRandom(None, &mut salt, BCRYPT_USE_SYSTEM_PREFERRED_RNG).ok().ok()? };
    Some(hex(&salt))
}

/// Ключ шифрования из мастер-пароля. Соль своя, не та, что у отпечатка: сохранённый отпечаток ключом не является.
pub fn master_key(password: &str, salt: &str) -> Option<Key> {
    derive(password, &unhex(salt)?)
}

/// Ответы на вопрос «это хозяин?».
pub const CANCELED: isize = 0;
pub const OWNER: isize = 1;
/// Windows Hello на компьютере нет или он не настроен.
pub const NO_HELLO: isize = 2;
/// Hello есть, но не подтвердил: исчерпаны попытки, занят, ошибка.
pub const DENIED: isize = 3;

/// Окно Windows Hello. Ответ приходит сообщением `message`: номер запроса и ответ из списка выше.
/// `false`: спросить не удалось.
pub fn verify(hwnd: HWND, message: u32, serial: usize) -> bool {
    let ask = || -> windows::core::Result<()> {
        let interop = factory::<UserConsentVerifier, IUserConsentVerifierInterop>()?;
        let op: IAsyncOperation<UserConsentVerificationResult> =
            unsafe { interop.RequestVerificationForWindowAsync(hwnd, &HSTRING::from("miniweb: показать пароль")) }?;
        let target = hwnd.0 as isize;
        op.when(move |result| {
            let answer = match result {
                Ok(UserConsentVerificationResult::Verified) => OWNER,
                Ok(UserConsentVerificationResult::Canceled) => CANCELED,
                Ok(UserConsentVerificationResult::DeviceNotPresent | UserConsentVerificationResult::NotConfiguredForUser | UserConsentVerificationResult::DisabledByPolicy) => NO_HELLO,
                _ => DENIED,
            };
            unsafe {
                let _ = PostMessageW(Some(HWND(target as _)), message, WPARAM(serial), LPARAM(answer));
            }
        })
    };
    ask().is_ok()
}

unsafe fn put(format: u32, bytes: &[u8]) -> Option<()> {
    let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).ok()?;
    let to = GlobalLock(memory) as *mut u8;
    if !to.is_null() {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), to, bytes.len());
        let _ = GlobalUnlock(memory);
        if SetClipboardData(format, Some(HANDLE(memory.0))).is_ok() {
            return Some(());
        }
    }
    let _ = GlobalFree(Some(memory));
    None
}

/// Кладёт в буфер обмена, не попадая в журнал буфера и в облако. Возвращает номер содержимого.
pub fn copy(hwnd: HWND, text: &str) -> Option<u32> {
    let wide: Vec<u8> = text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    unsafe {
        OpenClipboard(Some(hwnd)).ok()?;
        let done = EmptyClipboard().ok().and_then(|()| put(CF_UNICODETEXT.0 as u32, &wide));
        for name in [w!("ExcludeClipboardContentFromMonitorProcessing"), w!("CanIncludeInClipboardHistory"), w!("CanUploadToCloudClipboard")] {
            let _ = put(RegisterClipboardFormatW(name), &0u32.to_le_bytes());
        }
        let _ = CloseClipboard();
        done.map(|()| GetClipboardSequenceNumber())
    }
}

/// Убирает пароль из буфера, если там всё ещё он.
/// `false`: пароль там, а очистить не вышло.
pub fn clear(hwnd: HWND, number: u32) -> bool {
    unsafe {
        if GetClipboardSequenceNumber() != number {
            return true;
        }
        if OpenClipboard(Some(hwnd)).is_err() {
            return false;
        }
        let emptied = EmptyClipboard().is_ok();
        let _ = CloseClipboard();
        emptied
    }
}

/// Скрипт заполнения для главной рамки. Сайт проверяется ещё раз уже внутри страницы.
/// `auto`: без действия пользователя, поэтому набранное не трогаем.
pub fn fill_script(origin: &str, username: &str, password: &str, auto: bool) -> String {
    format!("{}({})", include_str!("fill.js"), serde_json::json!({ "origin": origin, "username": username, "password": password, "auto": auto }))
}
