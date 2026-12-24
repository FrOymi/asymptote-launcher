//! Матрица версий: выясняем, с какими версиями Minecraft ядро реально работает.
//!
//!   cargo run --example version_matrix -- scan
//!   cargo run --example version_matrix -- launch --sample
//!   cargo run --example version_matrix -- launch 1.7.10 1.12.2 26.1 --seconds 40
//!   cargo run --example version_matrix -- launch 1.21.1+fabric 1.20.1+forge 1.21.1+neoforge
//!
//! `scan` (дешёвый, без гигабайтов): скачивает ТОЛЬКО манифесты всех версий и индексы ассетов,
//! затем для каждой версии проверяет: разбирается ли манифест, собирается ли команда запуска,
//! остались ли нераскрытые `${...}`, поддерживаются ли её ассеты. Так видна граница «формат».
//!
//! `launch` (реальный): устанавливает версию, запускает игру и ждёт N секунд. Если процесс
//! упал раньше — это сбой (показываем код и последние строки вывода). Если жив — игра, скорее всего,
//! дошла до меню; это эвристика, окно можно посмотреть глазами. Так видна граница «реально работает».
//!
//! Всё хранится внутри проекта, в `target/version-matrix` (или в `--root`): системные папки не засоряются,
//! а после проверки её можно просто удалить.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::stream::{self, StreamExt};

use asymptote_core::launch::{build_command, LaunchInputs};
use asymptote_core::mojang::manifest::{VersionEntry, VersionKind, VersionManifest};
use asymptote_core::mojang::raw::AssetIndexInfo;
use asymptote_core::{
    noop_progress, Account, CancellationToken, Core, CoreError, DownloadTask, Downloader, GameLogLine,
    LaunchSettings, LauncherPaths, ProgressCallback, ProgressEvent,
};

type AnyResult<T> = Result<T, Box<dyn Error>>;

const USAGE: &str = "\
Usage: version_matrix [options] <command> [version ids...]

Commands:
  scan                 check manifests of ALL versions (no game files are downloaded)
  launch [ids...]      install and launch versions, wait N seconds, report alive/crashed;
                       <id>+fabric|quilt|forge|neoforge adds the advised mod loader

Options:
  --root DIR           data folder (default: asymptote-core/target/version-matrix)
  --types a,b          scan only these kinds: release,snapshot,old_beta,old_alpha
  --seconds N          how long a launched game must stay alive (default 30)
  --sample             launch: a built-in set of versions across all eras
  --java PATH          launch: use this java instead of the managed one
  --manifest-url URL   alternative version manifest (mirror / test server)
  --java-index-url URL alternative Java runtime index (mirror / test server)
";

struct Options {
    command: String,
    ids: Vec<String>,
    root: PathBuf,
    types: Vec<String>,
    seconds: u64,
    sample: bool,
    java: Option<PathBuf>,
    manifest_url: Option<String>,
    java_index_url: Option<String>,
}

fn parse_args() -> AnyResult<Options> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join("version-matrix");
    let mut opts = Options {
        command: String::new(),
        ids: Vec::new(),
        root,
        types: Vec::new(),
        seconds: 30,
        sample: false,
        java: None,
        manifest_url: None,
        java_index_url: None,
    };

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = |name: &str| args.next().ok_or_else(|| format!("{name} needs a value"));
        match arg.as_str() {
            "--root" => opts.root = value("--root")?.into(),
            "--types" => opts.types = value("--types")?.split(',').map(str::to_string).collect(),
            "--seconds" => opts.seconds = value("--seconds")?.parse()?,
            "--java" => opts.java = Some(value("--java")?.into()),
            "--manifest-url" => opts.manifest_url = Some(value("--manifest-url")?),
            "--java-index-url" => opts.java_index_url = Some(value("--java-index-url")?),
            "--sample" => opts.sample = true,
            "-h" | "--help" => {
                print!("{USAGE}");
                std::process::exit(0);
            }
            other if other.starts_with("--") => return Err(format!("unknown option {other}\n\n{USAGE}").into()),
            other if opts.command.is_empty() => opts.command = other.to_string(),
            other => opts.ids.push(other.to_string()),
        }
    }
    Ok(opts)
}

#[tokio::main]
async fn main() -> AnyResult<()> {
    tracing_subscriber::fmt().with_max_level(tracing::Level::WARN).init();
    let opts = parse_args()?;

    let mut core = Core::new(LauncherPaths::new(&opts.root))?;
    if let Some(url) = &opts.manifest_url {
        core = core.with_manifest_url(url.clone());
    }
    if let Some(url) = &opts.java_index_url {
        core = core.with_runtime_index_url(url.clone());
    }
    std::fs::create_dir_all(&opts.root)?;
    println!("Data folder: {}\n", opts.root.display());

    match opts.command.as_str() {
        "scan" => scan(&core, &opts).await,
        "launch" => launch(&core, &opts).await,
        _ => {
            print!("{USAGE}");
            Err("missing or unknown command".into())
        }
    }
}

// =====================================================================================
// scan
// =====================================================================================

struct ScanRow {
    id: String,
    kind: &'static str,
    format: &'static str,
    java: String,
    libs: usize,
    natives: usize,
    asset_id: Option<String>,
    assets: String,
    /// (категория, подробности)
    problems: Vec<(String, String)>,
}

fn kind_name(kind: VersionKind) -> &'static str {
    match kind {
        VersionKind::Release => "release",
        VersionKind::Snapshot => "snapshot",
        VersionKind::OldBeta => "old_beta",
        VersionKind::OldAlpha => "old_alpha",
        VersionKind::Other => "other",
    }
}

async fn scan(core: &Core, opts: &Options) -> AnyResult<()> {
    let manifest = core.fetch_version_list().await?;
    let entries: Vec<&VersionEntry> = manifest
        .versions
        .iter()
        .filter(|v| opts.types.is_empty() || opts.types.iter().any(|t| t == kind_name(v.kind)))
        .collect();
    println!("Scanning {} versions (newest first)...", entries.len());

    // 1. Манифесты версий. Ошибка одной версии не должна останавливать остальные.
    let downloader = Downloader::new(reqwest::Client::new()).with_retries(2);
    let (noop, cancel) = (noop_progress(), CancellationToken::new());
    let downloads: HashMap<String, Result<(), CoreError>> = stream::iter(entries.iter())
        .map(|entry| {
            let task = DownloadTask {
                url: entry.url.clone(),
                dest: core.paths().version_json(&entry.id),
                sha1: entry.sha1.clone(),
                size: None,
            };
            let (downloader, noop, cancel) = (&downloader, &noop, &cancel);
            async move { (entry.id.clone(), downloader.download_all(vec![task], noop, cancel).await) }
        })
        .buffer_unordered(16)
        .collect()
        .await;

    // 2. Разбор и сборка команды для каждой версии.
    let mut rows = Vec::new();
    let mut indexes: BTreeMap<String, AssetIndexInfo> = BTreeMap::new();
    for entry in &entries {
        let (row, index) = analyze(core, entry, &downloads[&entry.id]);
        if let Some(index) = index {
            indexes.entry(index.id.clone()).or_insert(index);
        }
        rows.push(row);
    }

    // 3. Индексы ассетов (их всего несколько десятков): ищем «древние» форматы.
    println!("Checking {} distinct asset indexes...", indexes.len());
    let flags = check_asset_indexes(core, &downloader, &indexes).await;
    for row in &mut rows {
        let Some(id) = row.asset_id.clone() else { continue };
        match flags.get(&id) {
            // Старые раскладки ассетов ядро поддерживает — только помечаем их в таблице.
            Some(Ok(flag)) if !flag.is_empty() => row.assets = format!("{id} [{flag}]"),
            Some(Err(err)) => row.problems.push(("asset index".into(), err.clone())),
            _ => {}
        }
    }

    report_scan(&rows, &opts.root)
}

fn analyze(core: &Core, entry: &VersionEntry, download: &Result<(), CoreError>) -> (ScanRow, Option<AssetIndexInfo>) {
    let mut row = ScanRow {
        id: entry.id.clone(),
        kind: kind_name(entry.kind),
        format: "?",
        java: "?".into(),
        libs: 0,
        natives: 0,
        asset_id: None,
        assets: "-".into(),
        problems: Vec::new(),
    };

    if let Err(err) = download {
        row.problems.push(("download".into(), err.to_string()));
        return (row, None);
    }
    let version = match core.load_version(&entry.id) {
        Ok(v) => v,
        Err(err) => {
            row.problems.push((format!("manifest: {}", err.kind()), err.to_string()));
            return (row, None);
        }
    };

    row.format = if version.arguments.jvm.is_empty() { "legacy" } else { "modern" };
    row.java = match &version.java {
        Some(j) => j.major_version.to_string(),
        None => "8*".into(), // у версий без javaVersion подразумевается Java 8
    };
    row.libs = version.libraries.len();
    row.natives = version
        .libraries
        .iter()
        .filter(|l| matches!(l.kind, asymptote_core::mojang::resolve::LibraryKind::Native { .. }))
        .count();
    if version.client.is_none() {
        row.problems.push(("client".into(), "no client.jar download in the manifest".into()));
    }

    // Собираем команду «на сухую»: с фиктивной Java, только чтобы увидеть аргументы.
    let account = Account::offline("Player");
    let settings = LaunchSettings::default();
    let command = build_command(&LaunchInputs {
        paths: core.paths(),
        platform: core.platform(),
        version: &version,
        account: &account,
        game_dir: Path::new("game"),
        java_path: Path::new("java"),
        settings: &settings,
        asset_layout: asymptote_core::AssetLayout::Objects,
    });
    match command {
        Ok(command) => {
            let leftovers = unresolved_placeholders(&command.args);
            if !leftovers.is_empty() {
                row.problems.push(("placeholders".into(), format!("not substituted: {}", leftovers.join(", "))));
            }
        }
        Err(err) => row.problems.push(("command".into(), err.to_string())),
    }

    let index = version.asset_index.clone();
    if let Some(index) = &index {
        row.asset_id = Some(index.id.clone());
        row.assets = index.id.clone();
    }
    (row, index)
}

fn unresolved_placeholders(args: &[String]) -> Vec<String> {
    let mut found = BTreeSet::new();
    for arg in args {
        let mut rest = arg.as_str();
        while let Some(start) = rest.find("${") {
            let after = &rest[start + 2..];
            let Some(end) = after.find('}') else { break };
            found.insert(after[..end].to_string());
            rest = &after[end + 1..];
        }
    }
    found.into_iter().collect()
}

/// Для каждого индекса: `Ok("")` — обычный, `Ok("virtual")` / `Ok("map_to_resources")` — старый формат.
async fn check_asset_indexes(
    core: &Core,
    downloader: &Downloader,
    indexes: &BTreeMap<String, AssetIndexInfo>,
) -> HashMap<String, Result<String, String>> {
    let (noop, cancel) = (noop_progress(), CancellationToken::new());
    let results: Vec<(String, Result<String, String>)> = stream::iter(indexes.values())
        .map(|index| {
            let dest = core.paths().asset_index(&index.id);
            let task = DownloadTask {
                url: index.url.clone(),
                dest: dest.clone(),
                sha1: Some(index.sha1.clone()),
                size: Some(index.size),
            };
            let (noop, cancel) = (&noop, &cancel);
            async move {
                let outcome = match downloader.download_all(vec![task], noop, cancel).await {
                    Err(err) => Err(err.to_string()),
                    Ok(()) => std::fs::read(&dest)
                        .map_err(|e| e.to_string())
                        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).map_err(|e| e.to_string()))
                        .map(|json| {
                            if json["virtual"].as_bool() == Some(true) {
                                "virtual".to_string()
                            } else if json["map_to_resources"].as_bool() == Some(true) {
                                "map_to_resources".to_string()
                            } else {
                                String::new()
                            }
                        }),
                };
                (index.id.clone(), outcome)
            }
        })
        .buffer_unordered(8)
        .collect()
        .await;
    results.into_iter().collect()
}

fn report_scan(rows: &[ScanRow], root: &Path) -> AnyResult<()> {
    // Полная таблица — в CSV.
    let csv_path = root.join("scan.csv");
    let mut csv = String::from("id,kind,format,java,libraries,natives,assets,problems\n");
    for r in rows {
        let problems = r.problems.iter().map(|(c, d)| format!("{c}: {d}")).collect::<Vec<_>>().join(" | ");
        csv.push_str(&format!(
            "{},{},{},{},{},{},{},{}\n",
            csv_cell(&r.id), r.kind, r.format, r.java, r.libs, r.natives, csv_cell(&r.assets), csv_cell(&problems)
        ));
    }
    std::fs::write(&csv_path, csv)?;

    let ok = rows.iter().filter(|r| r.problems.is_empty()).count();
    println!("\n=== Result: {ok} of {} versions look fine ===", rows.len());

    println!("\nBy kind:");
    let mut by_kind: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    for r in rows {
        let entry = by_kind.entry(r.kind).or_default();
        entry.0 += 1;
        entry.1 += usize::from(r.problems.is_empty());
    }
    for (kind, (total, good)) in &by_kind {
        println!("  {kind:<10} {good:>4} / {total:<4} ok");
    }

    println!("\nProblems grouped by reason:");
    let mut reasons: BTreeMap<&str, Vec<&ScanRow>> = BTreeMap::new();
    for r in rows {
        for (category, _) in &r.problems {
            reasons.entry(category.as_str()).or_default().push(r);
        }
    }
    if reasons.is_empty() {
        println!("  none");
    }
    for (category, list) in &reasons {
        let examples = list.iter().take(4).map(|r| r.id.as_str()).collect::<Vec<_>>().join(", ");
        println!("  - {category}: {} versions (e.g. {examples})", list.len());
        if let Some((_, detail)) = list[0].problems.iter().find(|(c, _)| c == category) {
            println!("      example detail: {}", short(detail, 140));
        }
    }

    // Граница среди релизов: манифест идёт от новых к старым.
    let releases: Vec<&ScanRow> = rows.iter().filter(|r| r.kind == "release").collect();
    if !releases.is_empty() {
        println!("\nReleases (newest to oldest):");
        match releases.iter().position(|r| !r.problems.is_empty()) {
            None => println!("  all {} releases pass, down to {}", releases.len(), releases.last().map_or("?", |r| r.id.as_str())),
            Some(0) => println!("  the newest release {} already has problems", releases[0].id),
            Some(i) => println!(
                "  {} down to {} pass; first problem at {} ({} releases before it are fine)",
                releases[0].id, releases[i - 1].id, releases[i].id, i
            ),
        }
        let bad: Vec<&str> = releases.iter().filter(|r| !r.problems.is_empty()).map(|r| r.id.as_str()).collect();
        if !bad.is_empty() {
            let shown: Vec<&str> = bad.iter().take(40).copied().collect();
            println!("  releases with problems ({}): {}{}", bad.len(), shown.join(", "), if bad.len() > 40 { ", ..." } else { "" });
        }
        let oldest_ok = releases.iter().rev().find(|r| r.problems.is_empty());
        println!("  oldest release that passes: {}", oldest_ok.map_or("none", |r| r.id.as_str()));
    }

    println!("\nFull table: {}", csv_path.display());
    println!("Note: 'passes' here means the manifest parses and a clean command line is built; use `launch` to prove the game starts.");
    Ok(())
}

// =====================================================================================
// launch
// =====================================================================================

struct LaunchRow {
    id: String,
    result: String,
    detail: String,
    seconds: f32,
    markers: String,
}

/// Набор версий из разных эпох: старый формат, граница 1.13, смены Java и т.д.
const SAMPLE: &[&str] = &[
    "1.7.10", "1.8.9", "1.12.2", "1.13.2", "1.16.5", "1.17.1", "1.18.2", "1.19.4", "1.20.1", "1.20.4", "1.20.6",
    "1.21.1", "1.21.4",
];

fn pick_ids(manifest: &VersionManifest, opts: &Options) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    if opts.sample {
        for id in SAMPLE {
            if manifest.find(id).is_some() {
                ids.push((*id).to_string());
            } else {
                println!("(sample) {id} is not in the manifest, skipped");
            }
        }
        if !ids.contains(&manifest.latest.release) {
            ids.push(manifest.latest.release.clone());
        }
    }
    ids.extend(opts.ids.iter().cloned());
    ids
}

async fn launch(core: &Core, opts: &Options) -> AnyResult<()> {
    let manifest = core.fetch_version_list().await?;
    let ids = pick_ids(&manifest, opts);
    if ids.is_empty() {
        return Err("no versions to launch: pass ids or use --sample".into());
    }
    println!("Launching {} versions, {} s each. A game window will appear for every version.\n", ids.len(), opts.seconds);

    let mut rows = Vec::new();
    for id in &ids {
        println!("=== {id} ===");
        let row = run_one(core, id, opts).await;
        println!("  -> {}{}\n", row.result, if row.detail.is_empty() { String::new() } else { format!(": {}", short(&row.detail, 160)) });
        rows.push(row);
    }

    println!("=== Summary ===");
    println!("{:<18} {:<16} {:>6}  markers", "version", "result", "sec");
    for r in &rows {
        println!("{:<18} {:<16} {:>6.1}  {}", r.id, r.result, r.seconds, r.markers);
    }
    let csv_path = opts.root.join("launch.csv");
    let mut csv = String::from("id,result,detail,seconds,markers\n");
    for r in &rows {
        csv.push_str(&format!("{},{},{},{:.1},{}\n", csv_cell(&r.id), r.result, csv_cell(&r.detail), r.seconds, csv_cell(&r.markers)));
    }
    std::fs::write(&csv_path, csv)?;
    println!("\nSaved: {}", csv_path.display());
    println!("ALIVE = process stayed up for the whole wait (the game most likely reached the menu: check the window).");
    Ok(())
}

/// `1.21.1+fabric` → версия с загрузчиком, который советует его сайт.
async fn with_loader(core: &Core, id: &str) -> AnyResult<String> {
    let Some((game, name)) = id.split_once('+') else { return Ok(id.to_string()) };
    let choices = core.loader_choices(game).await;
    let found = choices.into_iter().find(|c| format!("{:?}", c.kind).eq_ignore_ascii_case(name));
    let (kind, version) = found.and_then(|c| Some((c.kind, c.recommended?))).ok_or("no such loader for this version")?;
    println!("  {name} {version}");
    let build = asymptote_core::Instance {
        id: String::new(),
        name: String::new(),
        version_id: game.to_string(),
        loader: Some(asymptote_core::Loader { kind, version }),
        pack: None,
        max_memory_mb: None,
        created_at: 0,
    };
    Ok(core.prepare_build(&build)?)
}

async fn run_one(core: &Core, id: &str, opts: &Options) -> LaunchRow {
    let started = Instant::now();
    let fail = |result: &str, detail: String| LaunchRow {
        id: id.to_string(),
        result: result.to_string(),
        detail,
        seconds: started.elapsed().as_secs_f32(),
        markers: String::new(),
    };

    // 1. Установка (с выводом стадий).
    let stage_id = id.to_string();
    let progress: ProgressCallback = Arc::new(move |event| {
        if let ProgressEvent::Stage { stage } = event {
            println!("  [{stage_id}] {stage:?}");
        }
    });
    let install_id = match with_loader(core, id).await {
        Ok(id) => id,
        Err(err) => return fail("NO_LOADER", err.to_string()),
    };
    let version = match core.install_version(&install_id, progress, CancellationToken::new()).await {
        Ok(v) => v,
        Err(err) => return fail("INSTALL_FAILED", format!("{}: {err}", err.kind())),
    };

    // 2. Запуск.
    let settings = LaunchSettings { java_path: opts.java.clone(), ..Default::default() };
    let account = Account::offline("MatrixTest");
    let game_dir = core.paths().instance_dir(&format!("matrix-{}", id.replace(['/', '\\', ':'], "_")));

    let tail: Arc<Mutex<VecDeque<String>>> = Arc::default();
    let markers: Arc<Mutex<BTreeSet<&'static str>>> = Arc::default();
    let (tail_sink, marker_sink) = (Arc::clone(&tail), Arc::clone(&markers));
    let on_log = Arc::new(move |line: GameLogLine| {
        for (needle, name) in MARKERS {
            if line.line.contains(needle) {
                marker_sink.lock().unwrap().insert(name);
            }
        }
        let mut tail = tail_sink.lock().unwrap();
        if tail.len() >= 25 {
            tail.pop_front();
        }
        tail.push_back(line.line);
    });

    let mut game = match core.launch(&version, &account, &game_dir, &settings, on_log).await {
        Ok(g) => g,
        Err(err) => return fail("LAUNCH_FAILED", format!("{}: {err}", err.kind())),
    };

    // 3. Ждём: упал раньше времени — сбой, жив — успех.
    let wait_started = Instant::now();
    let outcome = tokio::time::timeout(Duration::from_secs(opts.seconds), game.wait()).await;
    let marker_text = markers.lock().unwrap().iter().copied().collect::<Vec<_>>().join(",");
    match outcome {
        Err(_elapsed) => {
            let _ = game.kill().await;
            LaunchRow {
                id: id.to_string(),
                result: "ALIVE".into(),
                detail: String::new(),
                seconds: wait_started.elapsed().as_secs_f32(),
                markers: marker_text,
            }
        }
        Ok(status) => {
            tokio::time::sleep(Duration::from_millis(300)).await; // дочитать хвост вывода
            let lines: Vec<String> = tail.lock().unwrap().iter().cloned().collect();
            println!("  last output lines:");
            for line in lines.iter().rev().take(12).rev() {
                println!("    | {}", short(line, 200));
            }
            let code = status.map(|c| format!("exit code {c:?}")).unwrap_or_else(|e| e.to_string());
            LaunchRow {
                id: id.to_string(),
                result: "EXITED_EARLY".into(),
                detail: format!("{code} after {:.0}s; last line: {}", wait_started.elapsed().as_secs_f32(), lines.last().cloned().unwrap_or_default()),
                seconds: wait_started.elapsed().as_secs_f32(),
                markers: marker_text,
            }
        }
    }
}

/// Строки вывода, по которым можно (грубо) понять, как далеко зашла загрузка. Это эвристика.
const MARKERS: &[(&str, &str)] = &[
    ("Setting user:", "user-set"),
    ("LWJGL Version", "lwjgl"),
    ("Backend library: LWJGL", "lwjgl"),
    ("OpenAL initialized", "audio"),
    ("Sound engine started", "audio"),
    ("Reloading ResourceManager", "resources"),
    ("Created: ", "atlas"),
];

// =====================================================================================

fn csv_cell(text: &str) -> String {
    format!("\"{}\"", text.replace('"', "\"\""))
}

fn short(text: &str, max: usize) -> String {
    let flat: String = text.chars().map(|c| if c == '\n' || c == '\r' { ' ' } else { c }).collect();
    if flat.chars().count() <= max {
        flat
    } else {
        format!("{}...", flat.chars().take(max).collect::<String>())
    }
}
