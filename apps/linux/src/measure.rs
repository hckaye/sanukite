// The measurement of scripts/measure-linux.sh. It types into the note that opens and searches,
// so it runs only where the variable SANUKITE_MEASURE names a file for the report and the Vault
// has the marker of that script.
use super::*;
use std::fs;

const NOTE: &str = "00/00000.md";
const WORDS: [&str; 5] = [
    "会議の決定",
    "次回の予定",
    "設計と試作",
    "作業記録",
    "日本語の検索",
];

pub(crate) struct Measurement {
    output: PathBuf,
    opened: Page,
    ready: Result<f64>,
}

// The kernel tells the start of a process in steps of 10 ms on the usual configuration.
fn since_start() -> Result<f64> {
    let stat = fs::read_to_string("/proc/self/stat")?;
    let fields = stat
        .rsplit_once(')')
        .context("Unexpected /proc/self/stat")?
        .1;
    let ticks: f64 = fields
        .split_whitespace()
        .nth(19)
        .context("No time of the start")?
        .parse()?;
    let mut now = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    let rate = unsafe {
        ensure!(
            libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut now) == 0,
            "No clock"
        );
        libc::sysconf(libc::_SC_CLK_TCK) as f64
    };
    Ok(now.tv_sec as f64 * 1e3 + now.tv_nsec as f64 / 1e6 - ticks * 1e3 / rate)
}

// The time when the next frame of the window has been painted.
async fn painted(ui: &Ui) -> Result<f64> {
    let clock = ui
        .win
        .frame_clock()
        .context("The window has no frame clock")?;
    let seen = Rc::new(Cell::new(None));
    let note = seen.clone();
    let handler = clock.connect_after_paint(move |_| {
        if note.get().is_none() {
            note.set(since_start().ok());
        }
    });
    ui.win.queue_draw();
    let begin = std::time::Instant::now();
    while seen.get().is_none() && begin.elapsed().as_secs() < 10 {
        glib::timeout_future(Duration::from_millis(1)).await;
    }
    clock.disconnect(handler);
    seen.get().context("No frame was painted")
}

// The memory of this process and of every process that it has started, in bytes.
fn memory() -> Result<Value> {
    let mut parents = vec![];
    for entry in fs::read_dir("/proc")?.flatten() {
        let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        let Ok(stat) = fs::read_to_string(entry.path().join("stat")) else {
            continue;
        };
        let parent = stat
            .rsplit_once(')')
            .and_then(|(_, f)| f.split_whitespace().nth(1)?.parse::<u32>().ok());
        parents.extend(parent.map(|parent| (pid, parent)));
    }
    let mut tree = vec![std::process::id()];
    let mut at = 0;
    while at < tree.len() {
        let parent = tree[at];
        tree.extend(
            parents
                .iter()
                .filter(|(_, p)| *p == parent)
                .map(|(pid, _)| *pid),
        );
        at += 1;
    }
    let mut sums = serde_json::Map::new();
    for pid in &tree {
        let rollup = fs::read_to_string(format!("/proc/{pid}/smaps_rollup"))?;
        for name in ["Rss", "Pss", "Pss_Anon", "Pss_File", "Pss_Shmem", "SwapPss"] {
            let size = rollup
                .lines()
                .find_map(|line| line.strip_prefix(name)?.strip_prefix(':'))
                .and_then(|rest| rest.trim().strip_suffix(" kB")?.parse::<u64>().ok())
                .with_context(|| format!("smaps_rollup has no {name}"))?;
            let sum = sums.get(name).and_then(Value::as_u64).unwrap_or(0);
            sums.insert(name.into(), json!(sum + size * 1024));
        }
    }
    sums.insert("processes".into(), json!(tree.len()));
    Ok(Value::Object(sums))
}

// Mesa draws GL with the processor where it has no driver for a GPU. Its textures and buffers are
// then memory of the client. The threads that draw have the name of that driver, and they also
// exist, without work, when GTK draws with Cairo.
fn software_gl() -> Result<bool> {
    let names = fs::read_dir("/proc/self/task")?
        .flatten()
        .filter_map(|task| fs::read_to_string(task.path().join("comm")).ok());
    Ok(names.into_iter().any(|name| name.starts_with("llvmpipe")))
}

impl Measurement {
    // Types one character as soon as the note that was open before accepts it.
    pub fn begin(ui: &Ui) -> Option<Self> {
        let output = PathBuf::from(std::env::var_os("SANUKITE_MEASURE")?);
        if !ui.root().join(".sanukite-bench").is_file() {
            return None;
        }
        let opened = ui.page.borrow().clone();
        let accept = || {
            let blank = !ui.root().join(NOTE).exists();
            ensure!(
                blank || opened.path == NOTE,
                "The note is not the one that was open before"
            );
            let before = ui.text().char_count();
            ui.insert("あ");
            ensure!(
                ui.text().char_count() == before + 1 && ui.dirty.get(),
                "The character was not accepted"
            );
            let ready = since_start();
            // The typed character is not saved.
            if let Some(timer) = ui.debounce.take() {
                timer.remove();
            }
            ready
        };
        let ready = accept();
        Some(Self {
            output,
            opened,
            ready,
        })
    }

    pub async fn finish(self, ui: Ui) -> Result<()> {
        let output = self.output.clone();
        let report = self.report(&ui).await;
        let failed = report.is_err();
        let report = report.unwrap_or_else(|e| json!({ "error": format!("{e:#}") }));
        fs::write(output, report.to_string())?;
        std::process::exit(failed.into())
    }

    async fn report(self, ui: &Ui) -> Result<Value> {
        let ready = self.ready?;
        let shown = painted(ui).await?;
        if std::env::var_os("SANUKITE_MEASURE_START_ONLY").is_some() {
            return Ok(json!({ "readyMs": ready, "shownMs": shown }));
        }
        ui.load(self.opened, 0);
        let begin = std::time::Instant::now();
        ui.refresh().await?;
        let refresh = begin.elapsed().as_secs_f64() * 1e3;
        glib::timeout_future(Duration::from_millis(500)).await;
        let notes = ui.filenames.borrow().len();
        let renderer = ui.win.renderer().context("The window has no renderer")?;
        let renderer = renderer.type_().name().to_owned();
        let mut report = json!({
            "readyMs": ready,
            "shownMs": shown,
            "refreshMs": refresh,
            "notes": notes,
            "memory": memory()?,
            "display": gdk::Display::default().map(|d| d.type_().name()),
            "softwareGl": software_gl()? && !renderer.contains("Cairo"),
            "renderer": renderer,
            "width": ui.win.width(),
            "height": ui.win.height(),
            "scale": ui.win.scale_factor(),
        });
        if notes < 10_000 {
            return Ok(report);
        }
        let mut times = vec![];
        for word in WORDS.iter().cycle().take(20) {
            // The field searches by itself a moment after its text changes. That search is let
            // through, and the one that is timed begins with nothing else under way.
            ui.query.set_text(word);
            glib::timeout_future(Duration::from_millis(400)).await;
            let begin = since_start()?;
            ui.search().await?;
            times.push(painted(ui).await? - begin);
            ensure!(ui.results.n_items() >= 20, "The search found too little");
        }
        times.sort_by(f64::total_cmp);
        report["searchMedianMs"] = json!((times[9] + times[10]) / 2.0);
        report["searchP95Ms"] = json!(times[18]);
        Ok(report)
    }
}
