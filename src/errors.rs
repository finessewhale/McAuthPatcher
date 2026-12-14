//! User-facing errors with localized messages and "what to do" hints.

use crate::tr;
use std::fmt;
use std::path::PathBuf;

#[derive(Debug)]
pub enum UserError {
    NotFound(PathBuf),
    NotAJar(PathBuf),
    NotAuthlib(PathBuf),
    UnknownLayout,
    NoAuthlibInServer,
    NothingFound(PathBuf),
    RelativeRoute { what: &'static str, route: String },
    BadBase(String),
    Whitespace { what: &'static str, url: String },
    ProfileUuidNotAtEnd,
    OutputForMany,
    Config { path: PathBuf, msg: String },
    BadUserAgent(String),
}

impl fmt::Display for UserError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use UserError::*;
        let s = match self {
            NotFound(p) => tr!(format!("not found: {}", p.display()), format!("не найдено: {}", p.display())),
            NotAJar(p) => tr!(
                format!("not a jar/zip archive: {}", p.display()),
                format!("это не jar/zip-архив: {}", p.display())
            ),
            NotAuthlib(p) => tr!(
                format!("{} is neither authlib nor a Minecraft server jar", p.display()),
                format!("{} - это не authlib и не server.jar Minecraft", p.display())
            ),
            UnknownLayout => tr!(
                "unsupported authlib layout: no session URL construction found".into(),
                "неподдерживаемая версия authlib: не найдено место формирования URL сессии".into()
            ),
            NoAuthlibInServer => tr!(
                "server jar does not bundle com.mojang:authlib".into(),
                "server.jar не содержит com.mojang:authlib".into()
            ),
            NothingFound(p) => tr!(
                format!("no authlib or server jars found in {}", p.display()),
                format!("в {} не найдено ни authlib, ни server.jar", p.display())
            ),
            RelativeRoute { what, route } => tr!(
                format!("{what} route '{route}' is relative, but no base URL is set"),
                format!("маршрут {what} '{route}' относительный, но базовый URL не задан")
            ),
            BadBase(b) => tr!(
                format!("base URL must start with http:// or https://: '{b}'"),
                format!("базовый URL должен начинаться с http:// или https://: '{b}'")
            ),
            Whitespace { what, url } => tr!(
                format!("{what} URL contains spaces: '{url}'"),
                format!("URL {what} содержит пробелы: '{url}'")
            ),
            ProfileUuidNotAtEnd => tr!(
                "this jar appends the UUID to a hard-coded profile URL, so {uuid} must be at the end of the profile route".into(),
                "этот jar дописывает UUID в конец URL профиля, поэтому {uuid} должен стоять в конце маршрута profile".into()
            ),
            OutputForMany => tr!(
                "-o points to a file, but several jars are being patched".into(),
                "-o указывает на файл, а патчится несколько jar".into()
            ),
            Config { path, msg } => tr!(
                format!("cannot read config {}: {msg}", path.display()),
                format!("не удалось прочитать конфиг {}: {msg}", path.display())
            ),
            BadUserAgent(ua) => tr!(
                format!("User-Agent may contain only printable ASCII characters: {ua:?}"),
                format!("User-Agent может содержать только печатные ASCII-символы: {ua:?}")
            ),
        };
        f.write_str(&s)
    }
}

impl std::error::Error for UserError {}

impl UserError {
    fn hint(&self) -> String {
        use UserError::*;
        match self {
            NotFound(_) => tr!(
                "Check the path. Tip: you can drag & drop a file into this window.",
                "Проверьте путь. Совет: файл можно просто перетащить в это окно."
            ),
            NotAJar(_) => tr!(
                "The file is damaged or not a jar. Re-download it (libraries.minecraft.net / your launcher).",
                "Файл повреждён или это не jar. Скачайте его заново (libraries.minecraft.net или через лаунчер)."
            ),
            NotAuthlib(_) => tr!(
                "Pass authlib-<version>.jar (.minecraft/libraries/com/mojang/authlib/<version>/) or the server's server.jar.",
                "Укажите authlib-<версия>.jar (.minecraft/libraries/com/mojang/authlib/<версия>/) или server.jar сервера."
            ),
            UnknownLayout => tr!(
                "This authlib version isn't supported yet. Send the output of `authlib-patcher info <jar>` to the developer.",
                "Эта версия authlib пока не поддерживается. Пришлите разработчику вывод `authlib-patcher info <jar>`."
            ),
            NoAuthlibInServer => tr!(
                "Unusual server jar (installer/modded?). Patch libraries/com/mojang/authlib/<version>/authlib-*.jar instead.",
                "Необычный server.jar (установщик/моды?). Пропатчите libraries/com/mojang/authlib/<версия>/authlib-*.jar."
            ),
            NothingFound(_) => tr!(
                "Point to a jar, .minecraft/libraries/com/mojang/authlib or the server folder.",
                "Укажите jar, папку .minecraft/libraries/com/mojang/authlib или папку сервера."
            ),
            RelativeRoute { .. } => tr!(
                "Add --base http://host:port, set `base` in the config, or pass a full URL.",
                "Добавьте --base http://хост:порт, задайте `base` в конфиге или укажите полный URL."
            ),
            BadBase(_) => tr!("Example: http://127.0.0.1:8080", "Пример: http://127.0.0.1:8080"),
            Whitespace { .. } => tr!(
                "Remove the spaces (a common copy-paste mistake).",
                "Уберите пробелы (частая ошибка при копировании)."
            ),
            ProfileUuidNotAtEnd => tr!(
                "Example: /gameprofile?uuid={uuid} or /profile/{uuid}",
                "Пример: /gameprofile?uuid={uuid} или /profile/{uuid}"
            ),
            OutputForMany => tr!(
                "Pass a folder to -o, or use --in-place.",
                "Укажите в -o папку или используйте --in-place."
            ),
            Config { .. } => tr!(
                "Fix or delete the file; `authlib-patcher config --init` writes a fresh one.",
                "Исправьте или удалите файл; `authlib-patcher config --init` создаст новый."
            ),
            BadUserAgent(_) => tr!(
                "Example: --user-agent \"Mozilla/5.0\". Use --no-user-agent to keep Java's default.",
                "Пример: --user-agent \"Mozilla/5.0\". --no-user-agent оставит стандартный заголовок Java."
            ),
        }
        .to_string()
    }
}

/// Finds a helpful hint for any error in the chain.
pub fn hint_for(e: &anyhow::Error) -> Option<String> {
    for c in e.chain() {
        if let Some(u) = c.downcast_ref::<UserError>() {
            return Some(u.hint());
        }
        if let Some(io) = c.downcast_ref::<std::io::Error>() {
            // 32/33 = ERROR_SHARING_VIOLATION / ERROR_LOCK_VIOLATION (file opened by another process)
            if io.kind() == std::io::ErrorKind::PermissionDenied || matches!(io.raw_os_error(), Some(32 | 33)) {
                return Some(
                    tr!(
                        "The file is in use or read-only. Close Minecraft, the launcher and the server, then retry.",
                        "Файл занят или только для чтения. Закройте Minecraft, лаунчер и сервер и повторите."
                    )
                    .into(),
                );
            }
            if io.kind() == std::io::ErrorKind::StorageFull {
                return Some(tr!("The disk is full.", "Закончилось место на диске.").into());
            }
        }
        if c.downcast_ref::<zip::result::ZipError>().is_some() {
            return Some(UserError::NotAJar(PathBuf::new()).hint());
        }
    }
    None
}
