mod classfile;
mod config;
mod errors;
mod i18n;
mod jar;
mod patch;
mod ui;

use anstream::println;
use anyhow::Result;
use clap::builder::styling::{AnsiColor, Styles};
use clap::{Args, CommandFactory, FromArgMatches, Parser, Subcommand};
use config::Config;
use errors::UserError;
use jar::{Backup, Hashes, Kind, Report};
use owo_colors::OwoColorize;
use patch::{Options, Routes};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

pub const DEF_JOIN: &str = "/session/minecraft/join";
pub const DEF_HAS_JOINED: &str = "/session/minecraft/hasJoined";
pub const DEF_PROFILE: &str = "/session/minecraft/profile/{uuid}";

const STYLES: Styles = Styles::styled()
    .header(AnsiColor::Green.on_default().bold())
    .usage(AnsiColor::Green.on_default().bold())
    .literal(AnsiColor::Cyan.on_default().bold())
    .placeholder(AnsiColor::Cyan.on_default())
    .error(AnsiColor::Red.on_default().bold())
    .valid(AnsiColor::Green.on_default())
    .invalid(AnsiColor::Yellow.on_default());

const EXAMPLES_EN: &str = "\
Examples:
  authlib-patcher                                   interactive wizard (or double-click the .exe)
  authlib-patcher patch authlib-13.0.85.jar -b http://127.0.0.1:8080 --join /join
  authlib-patcher patch server.jar --in-place       patch a 1.18+ server, keep server.jar.bak
  authlib-patcher patch .minecraft/libraries -o patched/
  authlib-patcher config -b http://127.0.0.1:8080 --join /join   remember settings
  authlib-patcher info authlib-13.0.85-patched.jar";

const EXAMPLES_RU: &str = "\
Примеры:
  authlib-patcher                                   интерактивный мастер (или двойной клик по .exe)
  authlib-patcher patch authlib-13.0.85.jar -b http://127.0.0.1:8080 --join /join
  authlib-patcher patch server.jar --in-place       пропатчить сервер 1.18+, оставив server.jar.bak
  authlib-patcher patch .minecraft/libraries -o patched/
  authlib-patcher config -b http://127.0.0.1:8080 --join /join   запомнить настройки
  authlib-patcher info authlib-13.0.85-patched.jar";

/// Points Mojang authlib (1.x - 13.x+) or a Minecraft server jar at your own auth/skin server.
/// Run without arguments for the interactive wizard.
#[derive(Parser)]
#[command(
    name = "authlib-patcher",
    version,
    styles = STYLES,
    args_conflicts_with_subcommands = true,
    disable_help_flag = true,
    disable_version_flag = true
)]
struct Cli {
    #[command(subcommand)]
    cmd: Option<Cmd>,
    /// Jars or folders to open in the wizard (drag & drop onto the .exe works too)
    #[arg(value_name = "PATH")]
    paths: Vec<PathBuf>,
    /// Interface language: ru | en [default: system language]
    #[arg(long, global = true, value_name = "ru|en", display_order = 900)]
    lang: Option<String>,
    /// Print help
    #[arg(short, long, global = true, action = clap::ArgAction::Help, display_order = 901)]
    help: Option<bool>,
    /// Print version
    #[arg(short = 'V', long, action = clap::ArgAction::Version, display_order = 902)]
    version: Option<bool>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Patch authlib / server jars without questions
    Patch(PatchArgs),
    /// Show what is inside a jar: version, session URLs, current routes
    Info {
        /// Jars to inspect
        #[arg(required = true, value_name = "PATH")]
        paths: Vec<PathBuf>,
    },
    /// Show or change the saved settings (authlib-patcher.toml)
    Config(ConfigArgs),
    /// Start the interactive wizard
    Wizard {
        /// Jars or folders
        #[arg(value_name = "PATH")]
        paths: Vec<PathBuf>,
        /// Settings file
        #[arg(short, long)]
        config: Option<PathBuf>,
    },
}

#[derive(Args, Clone, Default)]
struct RouteArgs {
    /// Base URL for relative routes, e.g. http://127.0.0.1:8080
    #[arg(short, long)]
    base: Option<String>,
    /// join route (client, POST) [default: /session/minecraft/join]
    #[arg(long)]
    join: Option<String>,
    /// hasJoined route (server, GET; ?username=&serverId= are appended) [default: /session/minecraft/hasJoined]
    #[arg(long)]
    has_joined: Option<String>,
    /// profile route, {uuid} = UUID without dashes [default: /session/minecraft/profile/{uuid}]
    #[arg(long)]
    profile: Option<String>,
    /// Keep Mojang's skin domain whitelist
    #[arg(long)]
    no_textures: bool,
    /// Keep signature checks of skins/properties
    #[arg(long)]
    no_signatures: bool,
    /// Keep the online chat/multiplayer privileges request
    #[arg(long)]
    no_user_api: bool,
    /// User-Agent header for authlib requests [default: Mozilla/5.0]
    #[arg(long, value_name = "UA", conflicts_with = "no_user_agent")]
    user_agent: Option<String>,
    /// Don't set a User-Agent (keep Java's default)
    #[arg(long)]
    no_user_agent: bool,
    /// Don't print a log line when the patched authlib is loaded
    #[arg(long)]
    no_log: bool,
}

#[derive(Args)]
struct PatchArgs {
    /// authlib jars, server.jar files or folders (searched recursively)
    #[arg(required = true, value_name = "PATH")]
    paths: Vec<PathBuf>,
    /// Output file (single input) or folder [default: <name>-patched.jar next to the input]
    #[arg(short, long, conflicts_with = "in_place")]
    output: Option<PathBuf>,
    /// Overwrite the input files (a .bak backup is made)
    #[arg(short, long)]
    in_place: bool,
    /// Don't make a .bak backup with --in-place
    #[arg(long, requires = "in_place")]
    no_backup: bool,
    #[command(flatten)]
    routes: RouteArgs,
    /// Settings file [default: ./authlib-patcher.toml or next to the program]
    #[arg(short, long)]
    config: Option<PathBuf>,
    /// Save the resulting settings to the config file
    #[arg(long)]
    save_config: bool,
    /// Print only the summary
    #[arg(short, long)]
    quiet: bool,
}

#[derive(Args)]
struct ConfigArgs {
    #[command(flatten)]
    routes: RouteArgs,
    /// Settings file [default: ./authlib-patcher.toml or next to the program]
    #[arg(short, long)]
    config: Option<PathBuf>,
    /// Write a fresh config with default values
    #[arg(long)]
    init: bool,
}

/// Russian help texts: (subcommand or "", arg id, text).
const HELP_RU: &[(&str, &str, &str)] = &[
    ("", "paths", "jar-файлы или папки для мастера (можно перетащить на .exe)"),
    ("", "lang", "Язык интерфейса: ru | en [по умолчанию: язык системы]"),
    ("patch", "paths", "authlib-*.jar, server.jar или папки (поиск рекурсивный)"),
    ("patch", "output", "Выходной файл (один вход) или папка [по умолчанию: <имя>-patched.jar рядом]"),
    ("patch", "in_place", "Перезаписать исходные файлы (создаётся копия .bak)"),
    ("patch", "no_backup", "Не создавать копию .bak при --in-place"),
    ("patch", "config", "Файл настроек [по умолчанию: ./authlib-patcher.toml или рядом с программой]"),
    ("patch", "save_config", "Сохранить итоговые настройки в файл настроек"),
    ("patch", "quiet", "Выводить только итог"),
    ("info", "paths", "jar-файлы для просмотра"),
    ("config", "config", "Файл настроек [по умолчанию: ./authlib-patcher.toml или рядом с программой]"),
    ("config", "init", "Создать новый файл настроек со значениями по умолчанию"),
    ("wizard", "paths", "jar-файлы или папки"),
    ("wizard", "config", "Файл настроек"),
];

const ROUTE_HELP_RU: &[(&str, &str)] = &[
    ("base", "Базовый URL для относительных маршрутов, напр. http://127.0.0.1:8080"),
    ("join", "Маршрут join (клиент, POST) [по умолчанию: /session/minecraft/join]"),
    ("has_joined", "Маршрут hasJoined (сервер, GET; добавляются ?username=&serverId=) [по умолчанию: /session/minecraft/hasJoined]"),
    ("profile", "Маршрут profile, {uuid} = UUID без дефисов [по умолчанию: /session/minecraft/profile/{uuid}]"),
    ("no_textures", "Оставить белый список доменов скинов Mojang"),
    ("no_signatures", "Оставить проверку подписей скинов/свойств"),
    ("no_user_api", "Оставить онлайн-запрос привилегий чата/мультиплеера"),
    ("user_agent", "Заголовок User-Agent для запросов authlib [по умолчанию: Mozilla/5.0]"),
    ("no_user_agent", "Не задавать User-Agent (оставить стандартный Java)"),
    ("no_log", "Не писать в лог сообщение при загрузке пропатченной authlib"),
];

fn localize(cmd: clap::Command) -> clap::Command {
    let examples = tr!(EXAMPLES_EN, EXAMPLES_RU);
    let mut cmd = cmd.after_help(examples).disable_help_subcommand(true);
    if !i18n::ru() {
        return cmd;
    }
    fn common(c: clap::Command) -> clap::Command {
        c.next_help_heading("Параметры")
            .subcommand_help_heading("Команды")
            .help_template("{about-with-newline}\n\x1b[1;32mИспользование:\x1b[0m {usage}\n\n{all-args}{after-help}")
    }
    cmd = common(cmd)
        .about("Перенаправляет Mojang authlib (1.x - 13.x+) или server.jar Minecraft на ваш сервер авторизации и скинов.\nЗапустите без аргументов, чтобы открыть интерактивный мастер.")
        .mut_arg("help", |a| a.help("Показать справку").help_heading("Параметры"))
        .mut_arg("version", |a| a.help("Показать версию").help_heading("Параметры"));
    let subs = [
        ("patch", "Пропатчить authlib / server.jar без вопросов"),
        ("info", "Показать, что внутри jar: версия, URL сессии, текущие маршруты"),
        ("config", "Показать или изменить сохранённые настройки (authlib-patcher.toml)"),
        ("wizard", "Запустить интерактивный мастер"),
    ];
    for (name, about) in subs {
        cmd = cmd.mut_subcommand(name, |mut s| {
            s = common(s).about(about);
            for (sub, id, text) in HELP_RU {
                if *sub == name {
                    let heading = if *id == "paths" { "Аргументы" } else { "Параметры" };
                    s = s.mut_arg(*id, |a| a.help(*text).help_heading(heading));
                }
            }
            if name == "patch" || name == "config" {
                for (id, text) in ROUTE_HELP_RU {
                    s = s.mut_arg(*id, |a| a.help(*text).help_heading("Параметры"));
                }
            }
            s
        });
    }
    for (sub, id, text) in HELP_RU {
        if sub.is_empty() {
            let heading = if *id == "paths" { "Аргументы" } else { "Параметры" };
            cmd = cmd.mut_arg(*id, |a| a.help(*text).help_heading(heading));
        }
    }
    cmd
}

pub fn check_base(base: &str) -> Result<(), UserError> {
    let b = base.trim();
    let host = b.strip_prefix("http://").or_else(|| b.strip_prefix("https://"));
    if host.is_none_or(|h| h.is_empty() || h.starts_with('/')) {
        return Err(UserError::BadBase(b.to_string()));
    }
    if b.chars().any(char::is_whitespace) {
        return Err(UserError::Whitespace { what: "base", url: b.to_string() });
    }
    Ok(())
}

/// Joins a route with the base URL (unless it already is a full URL) and validates it.
pub fn resolve(base: Option<&str>, route: &str, what: &'static str) -> Result<String, UserError> {
    let route = route.trim();
    let url = if route.starts_with("http://") || route.starts_with("https://") {
        route.to_string()
    } else {
        let base = base
            .map(str::trim)
            .filter(|b| !b.is_empty())
            .ok_or_else(|| UserError::RelativeRoute { what, route: route.to_string() })?;
        check_base(base)?;
        match (base.ends_with('/'), route.starts_with('/')) {
            (true, true) => format!("{}{}", base, &route[1..]),
            (false, false) => format!("{base}/{route}"),
            _ => format!("{base}{route}"),
        }
    };
    if url.chars().any(char::is_whitespace) {
        return Err(UserError::Whitespace { what, url });
    }
    Ok(url)
}

pub fn options_from(c: &Config) -> Result<Options> {
    let base = c.base.as_deref();
    let user_agent = c.user_agent.as_deref().unwrap_or(patch::DEFAULT_USER_AGENT).trim().to_string();
    if user_agent.chars().any(|ch| !(' '..='~').contains(&ch)) {
        return Err(UserError::BadUserAgent(user_agent).into());
    }
    Ok(Options {
        routes: Routes {
            join: resolve(base, c.join.as_deref().unwrap_or(DEF_JOIN), "join")?,
            has_joined: resolve(base, c.has_joined.as_deref().unwrap_or(DEF_HAS_JOINED), "hasJoined")?,
            profile: resolve(base, c.profile.as_deref().unwrap_or(DEF_PROFILE), "profile")?,
        },
        textures: c.textures.unwrap_or(true),
        signatures: c.signatures.unwrap_or(true),
        user_api: c.user_api.unwrap_or(true),
        user_agent,
        log: c.log_message.unwrap_or(true),
    })
}

/// Command-line values override the config.
fn merge(c: &Config, r: &RouteArgs) -> Config {
    Config {
        base: r.base.clone().or_else(|| c.base.clone()),
        join: r.join.clone().or_else(|| c.join.clone()),
        has_joined: r.has_joined.clone().or_else(|| c.has_joined.clone()),
        profile: r.profile.clone().or_else(|| c.profile.clone()),
        textures: if r.no_textures { Some(false) } else { c.textures },
        signatures: if r.no_signatures { Some(false) } else { c.signatures },
        user_api: if r.no_user_api { Some(false) } else { c.user_api },
        user_agent: if r.no_user_agent { Some(String::new()) } else { r.user_agent.clone().or_else(|| c.user_agent.clone()) },
        log_message: if r.no_log { Some(false) } else { c.log_message },
    }
}

/// Loads the config if present; returns (path, config).
fn load_config(explicit: Option<&Path>) -> Result<(Option<PathBuf>, Config)> {
    match config::locate(explicit) {
        Some(p) => {
            let c = config::load(&p)?;
            Ok((Some(p), c))
        }
        None => Ok((None, Config::default())),
    }
}

pub enum OutputMode {
    Beside,
    InPlace,
    Path(PathBuf),
}

pub struct Settings {
    pub opts: Options,
    pub output: OutputMode,
    pub backup: bool,
    pub quiet: bool,
}

pub struct Job {
    pub input: PathBuf,
    pub kind: Result<Kind>,
}

pub struct Collected {
    pub jobs: Vec<Job>,
    /// Unrelated jars found while scanning folders.
    pub skipped: usize,
}

pub struct Done {
    pub output: PathBuf,
    pub report: Report,
    pub hashes: Hashes,
    pub backup: Option<Backup>,
}

fn walk(dir: &Path, found: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            walk(&p, found);
        } else if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("jar"))
            && !p.file_stem().is_some_and(|s| s.to_string_lossy().ends_with("-patched"))
        {
            found.push(p);
        }
    }
}

/// Expands folders and detects what each jar is.
pub fn collect(paths: &[PathBuf]) -> Collected {
    let mut c = Collected { jobs: Vec::new(), skipped: 0 };
    let mut seen = std::collections::HashSet::new();
    let mut add = |c: &mut Collected, input: PathBuf, kind: Result<Kind>| {
        let key = std::fs::canonicalize(&input).unwrap_or_else(|_| input.clone());
        if seen.insert(key) {
            c.jobs.push(Job { input, kind });
        }
    };
    for p in paths {
        if p.is_dir() {
            let mut found = Vec::new();
            walk(p, &mut found);
            let before = c.jobs.len();
            for f in found {
                match jar::detect(&f) {
                    Ok(Some(k)) => add(&mut c, f, Ok(k)),
                    _ => c.skipped += 1,
                }
            }
            if c.jobs.len() == before {
                add(&mut c, p.clone(), Err(UserError::NothingFound(p.clone()).into()));
            }
        } else if !p.exists() {
            add(&mut c, p.clone(), Err(UserError::NotFound(p.clone()).into()));
        } else {
            let kind = jar::detect(p).and_then(|k| k.ok_or_else(|| UserError::NotAuthlib(p.clone()).into()));
            add(&mut c, p.clone(), kind);
        }
    }
    c
}

fn output_for(input: &Path, mode: &OutputMode, single: bool) -> (PathBuf, bool) {
    match mode {
        OutputMode::InPlace => (input.to_path_buf(), true),
        OutputMode::Beside => {
            let stem = input.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            (input.with_file_name(format!("{stem}-patched.jar")), false)
        }
        OutputMode::Path(p) if single && !p.is_dir() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("jar")) => {
            (p.clone(), false)
        }
        OutputMode::Path(dir) => (dir.join(input.file_name().unwrap_or_default()), false),
    }
}

/// Patches everything found in `paths`, prints progress and a summary. Returns true if all succeeded.
pub fn run_batch(paths: &[PathBuf], s: &Settings) -> bool {
    let collected = collect(paths);
    let ok_jobs = collected.jobs.iter().filter(|j| j.kind.is_ok()).count();
    if let OutputMode::Path(p) = &s.output {
        if ok_jobs > 1 && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("jar")) && !p.is_dir() {
            ui::print_error(&UserError::OutputForMany.into(), "");
            return false;
        }
    }

    if !s.quiet {
        println!();
        ui::print_routes(tr!("Routes:", "Маршруты:"), &s.opts.routes, Some(&s.opts));
    }

    let mut results = Vec::new();
    let n = ok_jobs;
    let mut i = 0;
    let skipped = collected.skipped;
    for job in collected.jobs {
        let kind = match job.kind {
            Ok(k) => k,
            Err(e) => {
                results.push((job.input, None, Err(e)));
                continue;
            }
        };
        i += 1;
        if !s.quiet {
            ui::job_header(i, n, &job.input, &kind);
        }
        let (output, in_place) = output_for(&job.input, &s.output, n == 1);
        let backup_path = (in_place && s.backup).then(|| {
            let mut name = job.input.file_name().unwrap_or_default().to_os_string();
            name.push(".bak");
            job.input.with_file_name(name)
        });
        let res = jar::patch_file(&job.input, &output, &kind, &s.opts, backup_path.as_deref());
        let res = res.map(|(report, hashes, backup)| {
            ui::print_report(&report, s.quiet);
            if !s.quiet {
                println!("  {} {}", ui::OK.green().bold(), tr!("done", "готово").green());
            }
            Done { output, report, hashes, backup }
        });
        if let (Err(e), false) = (&res, s.quiet) {
            ui::print_error(e, "  ");
        }
        results.push((job.input, Some(kind), res));
    }
    ui::summary(skipped, &results);
    results.iter().all(|(_, _, r)| r.is_ok())
}

fn cmd_patch(a: PatchArgs) -> Result<bool> {
    let (cfg_path, cfg) = load_config(a.config.as_deref())?;
    if let Some(p) = &cfg_path {
        if !a.quiet {
            println!("{} {}", tr!("settings:", "настройки:").dimmed(), p.display());
        }
    }
    let merged = merge(&cfg, &a.routes);
    let opts = options_from(&merged)?;
    if a.save_config {
        let p = cfg_path.unwrap_or_else(|| config::default_save_path(false));
        config::save(&p, &merged)?;
        println!("{} {} {}", ui::OK.green(), tr!("settings saved to", "настройки сохранены в"), p.display());
    }
    let output = match (a.in_place, a.output) {
        (true, _) => OutputMode::InPlace,
        (false, Some(p)) => OutputMode::Path(p),
        (false, None) => OutputMode::Beside,
    };
    Ok(run_batch(&a.paths, &Settings { opts, output, backup: !a.no_backup, quiet: a.quiet }))
}

fn cmd_info(paths: &[PathBuf]) -> bool {
    let mut ok = true;
    for (i, p) in paths.iter().enumerate() {
        if i > 0 {
            println!();
        }
        match jar::info(p) {
            Ok(d) => ui::print_info(p, &d),
            Err(e) => {
                ok = false;
                println!("{}", ui::file_name(p).bold());
                ui::print_error(&e, "  ");
            }
        }
    }
    ok
}

fn cmd_config(a: ConfigArgs) -> Result<bool> {
    let changed = a.routes.base.is_some()
        || a.routes.join.is_some()
        || a.routes.has_joined.is_some()
        || a.routes.profile.is_some()
        || a.routes.no_textures
        || a.routes.no_signatures
        || a.routes.no_user_api
        || a.routes.user_agent.is_some()
        || a.routes.no_user_agent
        || a.routes.no_log;
    let (path, cfg) = if a.init {
        let p = config::locate(a.config.as_deref()).unwrap_or_else(|| config::default_save_path(false));
        let c = Config {
            base: Some("http://127.0.0.1:8080".into()),
            join: Some(DEF_JOIN.into()),
            has_joined: Some(DEF_HAS_JOINED.into()),
            profile: Some(DEF_PROFILE.into()),
            ..Default::default()
        };
        (Some(p), c)
    } else {
        load_config(a.config.as_deref())?
    };
    let cfg = merge(&cfg, &a.routes);
    if a.init || changed {
        let p = path.unwrap_or_else(|| config::default_save_path(false));
        options_from(&cfg)?; // validate before writing
        config::save(&p, &cfg)?;
        println!("{} {} {}", ui::OK.green(), tr!("saved", "сохранено"), p.display().bold());
    } else if let Some(p) = &path {
        println!("{} {}", tr!("settings file:", "файл настроек:").dimmed(), p.display().bold());
    } else {
        println!(
            "{}\n{}",
            tr!("No settings file yet.", "Файла настроек пока нет.").yellow(),
            tr!(
                "Create one: authlib-patcher config --init  (or: config -b http://host:port --join /join ...)",
                "Создать: authlib-patcher config --init  (или: config -b http://хост:порт --join /join ...)"
            )
        );
        return Ok(true);
    }
    let opts = options_from(&cfg)?;
    ui::print_routes(tr!("Routes:", "Маршруты:"), &opts.routes, Some(&opts));
    Ok(true)
}

fn main() -> ExitCode {
    let (lang, args) = i18n::take_lang_arg();
    if let Some(l) = lang.as_deref().filter(|l| !["ru", "en"].contains(l)) {
        anstream::eprintln!("{} --lang {l}: ru | en", "error:".red().bold());
        return ExitCode::FAILURE;
    }
    i18n::init(lang.as_deref());
    let matches = localize(Cli::command()).get_matches_from(args);
    let cli = match Cli::from_arg_matches(&matches) {
        Ok(c) => c,
        Err(e) => e.exit(),
    };

    let (wizard, res) = match cli.cmd {
        Some(Cmd::Patch(a)) => (false, cmd_patch(a)),
        Some(Cmd::Info { paths }) => (false, Ok(cmd_info(&paths))),
        Some(Cmd::Config(a)) => (false, cmd_config(a)),
        Some(Cmd::Wizard { paths, config }) => (true, ui::wizard(paths, config)),
        None if !dialoguer::console::user_attended() && cli.paths.is_empty() => {
            let _ = localize(Cli::command()).print_help();
            (false, Ok(false))
        }
        None => (true, ui::wizard(cli.paths, None)),
    };
    let ok = match res {
        Ok(ok) => ok,
        Err(e) => {
            // Ctrl+C / closed prompt in the wizard is not an error worth a hint.
            if e.downcast_ref::<dialoguer::Error>().is_some() {
                println!();
            } else {
                ui::print_error(&e, "");
            }
            false
        }
    };
    if wizard {
        ui::pause();
    }
    if ok { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
