//! Console output: colors, per-file progress, summary, hints and the interactive wizard.

use crate::config::{self, Config};
use crate::errors::hint_for;
use crate::jar::{Backup, InfoData, Kind, Report};
use crate::patch::{Change, Routes};
use crate::{Done, OutputMode, Settings, tr};
use anstream::println;
use anyhow::Result;
use dialoguer::theme::ColorfulTheme;
use dialoguer::{Confirm, Input, MultiSelect, Select};
use owo_colors::OwoColorize;
use std::path::{Path, PathBuf};

pub const OK: &str = "√";
pub const FAIL: &str = "×";

pub fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string())
}

fn short_class(c: &str) -> &str {
    c.rsplit('/').next().unwrap_or(c)
}

pub fn rule(title: &str) {
    let line = "─".repeat(4);
    println!("\n{} {} {}", line.dimmed(), title.bold(), "─".repeat(40usize.saturating_sub(title.chars().count())).dimmed());
}

pub fn banner() {
    println!(
        "{} {} {}",
        "authlib-patcher".green().bold(),
        format!("v{}", env!("CARGO_PKG_VERSION")).dimmed(),
        tr!(
            "- point Minecraft authlib at your own auth server",
            "- перенаправление authlib Minecraft на ваш сервер авторизации"
        )
        .dimmed()
    );
}

pub fn print_routes(title: &str, r: &Routes, opts: Option<&crate::patch::Options>) {
    println!("{}", title.bold());
    for (k, v) in [("join", &r.join), ("hasJoined", &r.has_joined), ("profile", &r.profile)] {
        println!("  {:<11} {}", format!("{k}:").dimmed(), v.yellow());
    }
    if let Some(o) = opts {
        let flag = |on: bool| if on { OK.green().to_string() } else { FAIL.red().to_string() };
        println!(
            "  {:<11} {} {}  {} {}  {} {}  {} {}",
            tr!("patches:", "патчи:").dimmed(),
            flag(o.textures),
            tr!("skins", "скины"),
            flag(o.signatures),
            tr!("signatures", "подписи"),
            flag(o.user_api),
            tr!("offline privileges", "офлайн-привилегии"),
            flag(o.log),
            tr!("log message", "сообщение в логе"),
        );
        let ua = if o.user_agent.is_empty() { FAIL.red().to_string() } else { o.user_agent.yellow().to_string() };
        println!("  {:<11} {ua}", "User-Agent:".dimmed());
    }
}

fn describe_change(c: &Change) -> (String, String) {
    match c {
        Change::ConstantUrl(n) => (
            tr!(format!("{n} constantURL() call(s)"), format!("{n} вызов(а) constantURL()")),
            tr!("hook (session routes)", "хук (маршруты сессии)").into(),
        ),
        Change::DiscoveryUrl(n) => (
            tr!(format!("{n} discovery getUrl() call(s)"), format!("{n} вызов(а) discovery getUrl()")),
            tr!("hook (session routes)", "хук (маршруты сессии)").into(),
        ),
        Change::LiteralUrl { from, to } => (format!("URL '{from}'"), format!("'{to}'")),
        Change::HasSignature(n) => (
            tr!(format!("{n} Property.hasSignature() check(s)"), format!("{n} проверк(а/и) Property.hasSignature()")),
            "true".into(),
        ),
        Change::SignatureValidation(n) => (
            tr!(format!("{n} signature validation call(s)"), format!("{n} проверк(а/и) подписи")),
            "true".into(),
        ),
        Change::SignatureStateSigned => (
            "getPropertySignatureState()".into(),
            tr!("SIGNED (signatures always valid)", "SIGNED (подписи всегда валидны)").into(),
        ),
        Change::TextureWhitelist(m) => (
            format!("{m}()"),
            tr!("true (skins from any domain)", "true (скины с любых доменов)").into(),
        ),
        Change::OfflineUserApi => (
            "fetchProperties()".into(),
            tr!(
                "offline privileges (chat/servers/realms, no Mojang request)",
                "офлайн-привилегии (чат/серверы/Realms, без запроса к Mojang)"
            )
            .into(),
        ),
        Change::UserAgent(n) => (
            tr!(format!("{n} URL.openConnection() call(s)"), format!("{n} вызов(а) URL.openConnection()")),
            tr!("hook (User-Agent header)", "хук (заголовок User-Agent)").into(),
        ),
    }
}

pub fn job_header(i: usize, n: usize, path: &Path, kind: &Kind) {
    println!(
        "\n{} {}  {}",
        format!("[{i}/{n}]").cyan().bold(),
        file_name(path).bold(),
        format!("({})", kind.describe()).dimmed()
    );
}

pub fn print_report(r: &Report, quiet: bool) {
    if quiet {
        return;
    }
    if r.already_hooked {
        println!("  {}", tr!("already patched by authlib-patcher - updating routes", "уже пропатчен authlib-patcher - обновляю маршруты").yellow());
    }
    for (cls, changes) in &r.classes {
        println!("  {}", short_class(cls).cyan());
        for c in changes {
            let (from, to) = describe_change(c);
            println!("    {} {from} {} {}", "+".green().bold(), "→".dimmed(), to.green());
        }
    }
    if r.removed_signatures > 0 {
        println!(
            "  {}",
            tr!(
                format!("removed {} jar signature file(s) (META-INF)", r.removed_signatures),
                format!("удалено файлов подписи jar (META-INF): {}", r.removed_signatures)
            )
            .dimmed()
        );
    }
}

pub fn print_error(e: &anyhow::Error, indent: &str) {
    let mut msg = e.to_string();
    for c in e.chain().skip(1) {
        msg += &format!(": {c}");
    }
    println!("{indent}{} {msg}", tr!("error:", "ошибка:").red().bold());
    if let Some(h) = hint_for(e) {
        println!("{indent}{} {h}", tr!("what to do:", "что делать:").yellow().bold());
    }
}

fn fmt_size(n: u64) -> String {
    let kb = n as f64 / 1024.0;
    if kb >= 1024.0 {
        tr!(format!("{:.1} MB", kb / 1024.0), format!("{:.1} МБ", kb / 1024.0))
    } else {
        tr!(format!("{kb:.1} KB"), format!("{kb:.1} КБ"))
    }
}

pub fn summary(skipped: usize, results: &[(PathBuf, Option<Kind>, Result<Done>)]) {
    rule(tr!("Summary", "Итог"));
    let (mut ok, mut failed) = (0, 0);
    let (mut any_server, mut any_authlib) = (false, false);
    for (input, kind, res) in results {
        match res {
            Ok(d) => {
                ok += 1;
                match kind {
                    Some(Kind::Server { .. }) => any_server = true,
                    _ => any_authlib = true,
                }
                let target = if &d.output == input {
                    tr!("(replaced)", "(заменён)").dimmed().to_string()
                } else {
                    format!("{} {}", "→".dimmed(), d.output.display().bold())
                };
                println!("{} {} {target}", OK.green().bold(), file_name(input).bold());
                let k = |s: &str| format!("{s:<9}").dimmed().to_string();
                println!("    {} {} ({} {})", k(tr!("size", "размер")), fmt_size(d.hashes.size), d.hashes.size, tr!("bytes", "байт"));
                println!("    {} {}", k("SHA-1"), d.hashes.sha1);
                println!("    {} {}", k("SHA-256"), d.hashes.sha256);
                match &d.backup {
                    Some(Backup::Created(b)) => println!("    {} {}", k(tr!("backup", "копия")), b.display()),
                    Some(Backup::Kept(b)) => println!(
                        "    {} {} {}",
                        k(tr!("backup", "копия")),
                        b.display(),
                        tr!("(kept the existing one)", "(оставлена существующая)").dimmed()
                    ),
                    None => {}
                }
            }
            Err(e) => {
                failed += 1;
                println!("{} {}", FAIL.red().bold(), file_name(input).bold());
                print_error(e, "    ");
            }
        }
    }

    let mut line = tr!(format!("Done: {ok} patched"), format!("Готово: пропатчено {ok}"));
    if failed > 0 {
        line += &tr!(format!(", {failed} failed"), format!(", с ошибкой {failed}"));
    }
    if skipped > 0 {
        line += &tr!(
            format!(", {skipped} unrelated jar(s) skipped"),
            format!(", пропущено посторонних jar: {skipped}")
        );
    }
    println!();
    if failed == 0 {
        println!("{}", line.green().bold());
    } else {
        println!("{}", line.yellow().bold());
    }

    if any_server || any_authlib {
        println!("\n{}", tr!("Next steps:", "Что дальше:").bold());
    }
    if any_server {
        println!(
            "  • {}",
            tr!(
                "Server: just start it - the bundler extracts the patched authlib into libraries/ itself.",
                "Сервер: просто запустите его - он сам распакует пропатченный authlib в libraries/."
            )
        );
    }
    if any_authlib {
        println!(
            "  • {}",
            tr!(
                "Client: put the jar in place of the original authlib (keep the original file name).",
                "Клиент: положите jar вместо исходного authlib (имя файла должно остаться прежним)."
            )
        );
        println!(
            "  • {}",
            tr!(
                "If a launcher re-downloads it, update sha1/size of com.mojang:authlib in the version JSON (values above).",
                "Если лаунчер перекачивает файл - обновите sha1/size для com.mojang:authlib в JSON версии (значения выше)."
            )
        );
    }
}

pub fn print_info(path: &Path, d: &InfoData) {
    let kind = d.kind.as_ref().map(Kind::describe).unwrap_or_else(|| tr!("unknown jar", "неизвестный jar").into());
    println!("{}  {}", file_name(path).bold(), format!("({kind})").dimmed());
    match &d.session_class {
        Some(c) => println!("  {:<10} {}", tr!("session:", "сессия:").dimmed(), short_class(c).cyan()),
        None => println!("  {}", tr!("no session service - not an authlib jar", "нет сервиса сессий - это не authlib").red()),
    }
    for s in &d.strings {
        println!("  {:<10} {}", tr!("string:", "строка:").dimmed(), s.yellow());
    }
    match &d.routes {
        Some(r) => {
            print_routes(&format!("  {} {}", OK.green(), tr!("patched by authlib-patcher:", "пропатчен authlib-patcher:")), r, None);
            if let Some(ua) = &d.user_agent {
                println!("  {:<11} {}", "User-Agent:".dimmed(), ua.yellow());
            }
        }
        None => println!("  {}", tr!("not patched by authlib-patcher", "не пропатчен authlib-patcher").yellow()),
    }
}

pub fn pause() {
    if dialoguer::console::user_attended() {
        print!("\n{}", tr!("Press Enter to exit...", "Нажмите Enter, чтобы выйти..."));
        let _ = std::io::Write::flush(&mut anstream::stdout());
        let _ = std::io::stdin().read_line(&mut String::new());
    }
}

/// Splits a pasted/dragged line into paths (handles quotes and PowerShell's `& '...'`).
pub fn parse_paths(line: &str) -> Vec<PathBuf> {
    let t = line.trim().trim_start_matches("& ").trim();
    let whole = t.trim_matches(|c| c == '"' || c == '\'');
    if !whole.is_empty() && Path::new(whole).exists() {
        return vec![PathBuf::from(whole)];
    }
    let (mut out, mut cur, mut quote) = (Vec::new(), String::new(), None);
    for ch in t.chars() {
        match (quote, ch) {
            (None, '"' | '\'') => quote = Some(ch),
            (Some(q), c) if c == q => quote = None,
            (None, c) if c.is_whitespace() => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            (_, c) => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out.into_iter().filter(|s| s != "&").map(PathBuf::from).collect()
}

fn ask_route(theme: &ColorfulTheme, prompt: &str, default: String, base: &str, what: &'static str) -> Result<String> {
    let base = base.to_string();
    Ok(Input::<String>::with_theme(theme)
        .with_prompt(prompt)
        .default(default)
        .validate_with(move |s: &String| crate::resolve(Some(&base), s, what).map(|_| ()).map_err(|e| e.to_string()))
        .interact_text()?)
}

/// Interactive mode: started without arguments (double click) or with dropped files.
pub fn wizard(mut paths: Vec<PathBuf>, config_override: Option<PathBuf>) -> Result<bool> {
    let theme = ColorfulTheme::default();
    banner();
    println!();

    // 1. What to patch
    loop {
        if paths.is_empty() {
            println!(
                "{}",
                tr!(
                    "Drag & drop authlib-*.jar, server.jar or a folder into this window and press Enter.",
                    "Перетащите в это окно authlib-*.jar, server.jar или папку и нажмите Enter."
                )
                .dimmed()
            );
            let line: String = Input::with_theme(&theme)
                .with_prompt(tr!("Files", "Файлы"))
                .allow_empty(true)
                .interact_text()?;
            paths = parse_paths(&line);
            if paths.is_empty() {
                continue;
            }
        }
        let collected = crate::collect(&paths);
        println!("\n{}", tr!("Found:", "Найдено:").bold());
        for j in &collected.jobs {
            match &j.kind {
                Ok(k) => println!("  {} {}  {}", OK.green(), j.input.display(), format!("({})", k.describe()).dimmed()),
                Err(e) => {
                    println!("  {} {}", FAIL.red(), j.input.display());
                    print_error(e, "      ");
                }
            }
        }
        if collected.skipped > 0 {
            println!(
                "  {}",
                tr!(format!("{} unrelated jar(s) skipped", collected.skipped), format!("пропущено посторонних jar: {}", collected.skipped))
                    .dimmed()
            );
        }
        if collected.jobs.iter().any(|j| j.kind.is_ok()) {
            break;
        }
        println!("{}", tr!("Nothing to patch - try again.", "Патчить нечего - попробуйте ещё раз.").yellow());
        paths.clear();
    }

    // 2. Settings
    let cfg_path = config::locate(config_override.as_deref());
    let mut cfg = match &cfg_path {
        Some(p) => config::load(p).unwrap_or_else(|e| {
            print_error(&e, "");
            Config::default()
        }),
        None => Config::default(),
    };
    let mut use_saved = false;
    if cfg_path.is_some() && cfg.base.is_some() {
        if let Ok(opts) = crate::options_from(&cfg) {
            println!();
            print_routes(
                &tr!(
                    format!("Saved settings ({}):", cfg_path.as_ref().unwrap().display()),
                    format!("Сохранённые настройки ({}):", cfg_path.as_ref().unwrap().display())
                ),
                &opts.routes,
                Some(&opts),
            );
            use_saved = Confirm::with_theme(&theme)
                .with_prompt(tr!("Use them?", "Использовать их?"))
                .default(true)
                .interact()?;
        }
    }
    if !use_saved {
        println!(
            "\n{}",
            tr!(
                "Server routes (press Enter to keep the suggested value). {uuid} = player UUID without dashes.",
                "Маршруты сервера (Enter - оставить предложенное). {uuid} = UUID игрока без дефисов."
            )
            .dimmed()
        );
        let base: String = Input::with_theme(&theme)
            .with_prompt(tr!("Auth server URL", "URL сервера авторизации"))
            .default(cfg.base.clone().unwrap_or_else(|| "http://127.0.0.1:8080".into()))
            .validate_with(|s: &String| crate::check_base(s).map_err(|e| e.to_string()))
            .interact_text()?;
        let join = ask_route(&theme, "join", cfg.join.clone().unwrap_or(crate::DEF_JOIN.into()), &base, "join")?;
        let has_joined = ask_route(
            &theme,
            "hasJoined",
            cfg.has_joined.clone().unwrap_or(crate::DEF_HAS_JOINED.into()),
            &base,
            "hasJoined",
        )?;
        let profile = ask_route(&theme, "profile", cfg.profile.clone().unwrap_or(crate::DEF_PROFILE.into()), &base, "profile")?;
        let ua = cfg.user_agent.clone().unwrap_or(crate::patch::DEFAULT_USER_AGENT.into());
        let ua_label = if ua.is_empty() { crate::patch::DEFAULT_USER_AGENT.to_string() } else { ua.clone() };
        let items = [
            tr!("Skins from any domain", "Скины с любых доменов").to_string(),
            tr!("Accept unsigned skins/properties", "Принимать скины/свойства без подписи").to_string(),
            tr!("Offline chat/servers/realms privileges", "Офлайн-доступ к чату/серверам/Realms").to_string(),
            tr!(format!("User-Agent header ({ua_label})"), format!("Заголовок User-Agent ({ua_label})")),
            tr!("Log message when authlib loads", "Сообщение в логе при загрузке authlib").to_string(),
        ];
        let defaults = [
            cfg.textures.unwrap_or(true),
            cfg.signatures.unwrap_or(true),
            cfg.user_api.unwrap_or(true),
            !ua.is_empty(),
            cfg.log_message.unwrap_or(true),
        ];
        let chosen = MultiSelect::with_theme(&theme)
            .with_prompt(tr!("Extra patches (Space - toggle, Enter - confirm)", "Доп. патчи (Пробел - вкл/выкл, Enter - готово)"))
            .items(&items)
            .defaults(&defaults)
            .interact()?;
        cfg = Config {
            base: Some(base),
            join: Some(join),
            has_joined: Some(has_joined),
            profile: Some(profile),
            textures: Some(chosen.contains(&0)),
            signatures: Some(chosen.contains(&1)),
            user_api: Some(chosen.contains(&2)),
            user_agent: Some(if chosen.contains(&3) { ua_label } else { String::new() }),
            log_message: Some(chosen.contains(&4)),
        };
        let save_path = cfg_path.clone().unwrap_or_else(|| config::default_save_path(true));
        if Confirm::with_theme(&theme)
            .with_prompt(tr!(
                format!("Remember these settings ({})?", save_path.display()),
                format!("Запомнить настройки ({})?", save_path.display())
            ))
            .default(true)
            .interact()?
        {
            match config::save(&save_path, &cfg) {
                Ok(()) => println!("  {} {}", OK.green(), tr!("saved", "сохранено")),
                Err(e) => print_error(&e, "  "),
            }
        }
    }
    let opts = crate::options_from(&cfg)?;

    // 3. Where to write
    let modes = [
        tr!("Create a copy next to it (*-patched.jar) - recommended", "Создать копию рядом (*-patched.jar) - рекомендуется"),
        tr!("Replace the original file (a .bak backup is kept)", "Заменить исходный файл (останется копия .bak)"),
    ];
    let mode = Select::with_theme(&theme)
        .with_prompt(tr!("Output", "Куда сохранить"))
        .items(&modes)
        .default(0)
        .interact()?;
    let settings = Settings {
        opts,
        output: if mode == 0 { OutputMode::Beside } else { OutputMode::InPlace },
        backup: true,
        quiet: false,
    };
    Ok(crate::run_batch(&paths, &settings))
}
