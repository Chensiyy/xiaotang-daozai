//! Local Codex Desktop activity, independent of quota polling and remote accounts.
use crate::{
    paint::{Card, H},
    theme::{self, W},
};
use chrono::{DateTime, Local};
use eframe::egui::{self, Color32};
use std::{
    collections::HashMap,
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::mpsc,
    time::{Duration, SystemTime},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Unknown,
    Silent,
    Running,
    Complete,
    Aborted,
    Failed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Activity {
    phase: Phase,
    started: Option<i64>,
    finished: Option<i64>,
    duration_ms: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Thread {
    id: String,
    title: String,
    time: i64,
    unread: bool,
    activity: Activity,
}

#[derive(Clone, Default, PartialEq, Eq)]
struct Snapshot {
    recent: Vec<Thread>,
    running: bool,
    unread: bool,
}

impl Snapshot {
    fn record(&mut self, row: Thread) {
        self.running |= row.activity.phase == Phase::Running;
        self.unread |= row.unread;
        if self.recent.len() < 5 {
            self.recent.push(row);
        }
    }
    fn color(&self) -> Option<Color32> {
        if self.running {
            Some(Color32::from_rgb(255, 196, 66))
        } else if self.unread {
            Some(Color32::from_rgb(76, 216, 126))
        } else {
            None
        }
    }
}

#[derive(Default)]
pub(crate) struct Monitor {
    receiver: Option<mpsc::Receiver<Option<Snapshot>>>,
    stop: Option<mpsc::Sender<()>>,
    snapshot: Option<Snapshot>,
    open_error: bool,
}

impl Monitor {
    pub(crate) fn tick(&mut self, ctx: &egui::Context, enabled: bool) {
        if !enabled {
            *self = Self::default();
            return;
        }
        if self.receiver.is_none() {
            let (tx, rx) = mpsc::sync_channel(1);
            let (stop, cancelled) = mpsc::channel();
            self.stop = Some(stop);
            let ctx = ctx.clone();
            self.receiver = Some(rx);
            std::thread::spawn(move || {
                let mut cache = HashMap::new();
                let mut previous = None;
                loop {
                    let value = scan(&mut cache);
                    if value != previous {
                        previous = value.clone();
                        if tx.send(value).is_err() {
                            break;
                        }
                        ctx.request_repaint();
                    }
                    if !matches!(
                        cancelled.recv_timeout(Duration::from_secs(2)),
                        Err(mpsc::RecvTimeoutError::Timeout)
                    ) {
                        break;
                    }
                }
            });
        }
        if let Some(value) = self.receiver.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.snapshot = value;
        }
    }

    pub(crate) fn dot(&self, c: &Card, x: f32, y: f32) {
        if let Some(color) = self.snapshot.as_ref().and_then(Snapshot::color) {
            c.circle(x, y, 3.7, Color32::BLACK);
            c.circle(x, y, 2.7, color);
        }
    }

    pub(crate) fn panel(&mut self, c: &Card) {
        c.seg((198., 55.), (198., 157.), 1., theme::BTN);
        let caption = if self.open_error {
            "无法打开 Codex 链接"
        } else {
            "最近对话"
        };
        c.centered_text(206., 61., caption, 10., W::Regular, theme::GRAY, H::Left);
        let Some(snapshot) = &self.snapshot else {
            c.text(
                206.,
                106.,
                "暂未读到本机对话",
                11.,
                W::Regular,
                theme::GRAY,
                H::Left,
            );
            return;
        };
        if snapshot.recent.is_empty() {
            c.text(
                206.,
                105.,
                "暂无对话",
                11.,
                W::Regular,
                theme::GRAY,
                H::Left,
            );
        }
        for (i, row) in snapshot.recent.iter().enumerate() {
            let y = 77. + i as f32 * 18.;
            let status = match row.activity.phase {
                Phase::Silent => "长时间无活动",
                Phase::Running => "执行中",
                Phase::Failed => "执行失败",
                Phase::Aborted => "已中止",
                _ if row.unread => "未读",
                Phase::Complete => "已完成",
                Phase::Unknown => "状态未知",
            };
            let time = DateTime::from_timestamp_millis(row.time)
                .map(|t| t.with_timezone(&Local).format("%m/%d %H:%M").to_string())
                .unwrap_or_default();
            let hit = c.hit(204., y - 8., 173., 16., ("codex-thread", &row.id));
            if hit.hovered() {
                c.fill(204., y - 8., 173., 16., 5., theme::BTN_HOVER);
            }
            c.centered_text(
                215.,
                y,
                &c.fit(&row.title, 10.5, W::Semibold, 123.),
                10.5,
                W::Semibold,
                theme::WHITE,
                H::Left,
            );
            let dot = match row.activity.phase {
                Phase::Running => Color32::GOLD,
                _ if row.unread => Color32::LIGHT_GREEN,
                Phase::Failed => Color32::LIGHT_RED,
                _ => theme::DIM,
            };
            c.circle(208., y, 2.1, dot);
            let short_time = DateTime::from_timestamp_millis(row.time)
                .map(|at| {
                    let at = at.with_timezone(&Local);
                    at.format(if at.date_naive() == Local::now().date_naive() {
                        "%H:%M"
                    } else {
                        "%m/%d"
                    })
                    .to_string()
                })
                .unwrap_or_default();
            c.centered_text(376., y, &short_time, 9., W::Regular, theme::GRAY, H::Right);
            let mut detail = format!("{}\n最近活动  {} · {status}", row.title, time);
            for (label, stamp) in [
                ("开始", row.activity.started),
                ("结束", row.activity.finished),
            ] {
                if let Some(t) = stamp.and_then(|s| DateTime::from_timestamp(s, 0)) {
                    detail.push_str(&format!(
                        "\n{label}  {}",
                        t.with_timezone(&Local).format("%m/%d %H:%M:%S")
                    ));
                }
            }
            if let Some(ms) = row.activity.duration_ms {
                detail.push_str(&format!("\n耗时  {}分{}秒", ms / 60000, ms / 1000 % 60));
            }
            if hit.on_hover_text(detail).clicked() {
                self.open_error = !open(&row.id);
            }
        }
    }
}

fn valid_id(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}

#[cfg(windows)]
fn open(id: &str) -> bool {
    use windows::{
        core::{w, PCWSTR},
        Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    };
    if !valid_id(id) {
        return false;
    }
    let link: Vec<_> = format!("codex://threads/{id}")
        .encode_utf16()
        .chain(Some(0))
        .collect();
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(link.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
        .0 as isize
            > 32
    }
}
#[cfg(not(windows))]
fn open(_: &str) -> bool {
    false
}

fn lifecycle(line: &[u8]) -> Option<Activity> {
    // Large model/tool records often contain quoted event names; only trust the outer envelope.
    if !line.windows(9).any(|w| w == b"event_msg") {
        return None;
    }
    let event: serde_json::Value = serde_json::from_slice(line).ok()?;
    if event["type"] != "event_msg" {
        return None;
    }
    let p = &event["payload"];
    let phase = match p["type"].as_str()? {
        "task_started" | "user_message" => Some(Phase::Running),
        "task_complete" if !p["error"].is_null() => Some(Phase::Failed),
        "task_complete" => Some(Phase::Complete),
        "turn_aborted" => Some(Phase::Aborted),
        _ => None,
    }?;
    let at = event["timestamp"]
        .as_str()
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|t| t.timestamp());
    Some(Activity {
        phase,
        started: p["started_at"]
            .as_i64()
            .or(at.filter(|_| phase == Phase::Running)),
        finished: p["completed_at"]
            .as_i64()
            .or(at.filter(|_| phase != Phase::Running)),
        duration_ms: p["duration_ms"].as_i64().filter(|v| *v >= 0),
    })
}

// Search backwards to the last complete lifecycle record. Long images/tool results are
// skipped without loading the whole rollout; a partially written final line is ignored.
fn read_phase(path: &Path) -> std::io::Result<Activity> {
    let mut file = File::open(path)?;
    let mut end = file.metadata()?.len();
    let mut block = [0u8; 32768];
    let mut line = Vec::new();
    let mut skip = true;
    while end > 0 {
        let n = end.min(block.len() as u64) as usize;
        end -= n as u64;
        file.seek(SeekFrom::Start(end))?;
        file.read_exact(&mut block[..n])?;
        for &b in block[..n].iter().rev() {
            if b == b'\n' {
                if !skip {
                    line.reverse();
                    if let Some(phase) = lifecycle(&line) {
                        return Ok(phase);
                    }
                }
                line.clear();
                skip = false;
            } else if !skip {
                if line.len() == 4 * 1024 * 1024 {
                    line.clear();
                    skip = true;
                } else {
                    line.push(b);
                }
            }
        }
    }
    line.reverse();
    Ok(if skip {
        Activity::default()
    } else {
        lifecycle(&line).unwrap_or_default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_unread_clears_on_read_and_ignores_remote_hosts() {
        let id = "01234567-89ab-cdef-0123-456789abcdef";
        let state = |local: Vec<&str>| {
            serde_json::json!({
            "version":1, "unreadByIdentity":{"account":{"local:device":local,"durable:remote":[id]}}
        }).to_string()
        };
        assert!(desktop_unread(&state(vec![id])).contains(id));
        assert!(desktop_unread(&state(vec![])).is_empty());
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "requires the current user's Codex Desktop history"]
    fn reads_installed_desktop_history() {
        let mut cache = Cache::new();
        let state = scan(&mut cache).expect("open Codex Desktop database read-only");
        assert_eq!(state.recent.len(), 5);
        assert!(state.recent.windows(2).all(|w| w[0].time >= w[1].time));
        assert!(state
            .recent
            .iter()
            .any(|row| row.activity.phase != Phase::Unknown));
        assert!(!cache.is_empty());
    }

    #[test]
    fn completion_uses_the_recorded_turn_times() {
        let event = br#"{"type":"event_msg","payload":{"type":"task_complete","started_at":1000,"completed_at":1065,"duration_ms":65123}}"#;
        let turn = lifecycle(event).unwrap();
        assert_eq!(
            (turn.phase, turn.started, turn.finished, turn.duration_ms),
            (Phase::Complete, Some(1000), Some(1065), Some(65123))
        );
        assert!(
            lifecycle(br#"{"type":"response_item","payload":{"type":"task_complete"}}"#).is_none()
        );
    }

    #[test]
    fn badge_observes_all_threads_and_prioritizes_running() {
        let row = |i: usize, unread, phase| Thread {
            id: i.to_string(),
            title: format!("对话 {i}"),
            time: 10 - i as i64,
            unread,
            activity: Activity {
                phase,
                ..Default::default()
            },
        };
        let mut state = Snapshot::default();
        for i in 0..5 {
            state.record(row(i, false, Phase::Complete));
        }
        assert_eq!(state.color(), None);
        state.record(row(5, true, Phase::Complete));
        assert_eq!(state.color(), Some(Color32::from_rgb(76, 216, 126)));
        state.record(row(6, false, Phase::Running));
        assert_eq!(state.color(), Some(Color32::from_rgb(255, 196, 66)));
        assert_eq!(
            state
                .recent
                .iter()
                .map(|r| r.id.as_str())
                .collect::<Vec<_>>(),
            ["0", "1", "2", "3", "4"]
        );
    }

    #[test]
    fn lifecycle_tolerates_long_and_partial_records() {
        let dir = std::env::temp_dir()
            .join("CodexWork")
            .join(format!("daozai-lifecycle-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("rollout.jsonl");
        let event = |kind: &str| {
            format!("{{\"type\":\"event_msg\",\"payload\":{{\"type\":\"{kind}\"}}}}\n")
        };
        for (kind, want) in [
            ("task_started", Phase::Running),
            ("task_complete", Phase::Complete),
            ("turn_aborted", Phase::Aborted),
        ] {
            let contents = format!(
                "{}{}{}\n{}",
                event("task_started"),
                event(kind),
                "x".repeat(68000),
                event("task_started").trim_end()
            );
            std::fs::write(&path, &contents).unwrap();
            assert_eq!(read_phase(&path).unwrap().phase, want);
            let zipped = dir.join("rollout.jsonl.zst");
            std::fs::write(&zipped, zstd::encode_all(contents.as_bytes(), 1).unwrap()).unwrap();
            assert_eq!(read_compressed_phase(&zipped).unwrap().phase, want);
            std::fs::remove_file(zipped).unwrap();
        }
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(dir).unwrap();
        assert!(valid_id("01234567-89ab-cdef-0123-456789abcdef"));
        assert!(!valid_id("../other"));
    }
}

fn read_compressed_phase(path: &Path) -> std::io::Result<Activity> {
    use std::io::{BufRead, BufReader};
    let mut reader = BufReader::new(zstd::Decoder::new(File::open(path)?)?);
    let mut activity = Activity::default();
    let mut line = Vec::new();
    loop {
        line.clear();
        let n = reader
            .by_ref()
            .take(4 * 1024 * 1024)
            .read_until(b'\n', &mut line)?;
        if n == 0 {
            break;
        }
        if line.last() != Some(&b'\n') {
            reader.skip_until(b'\n')?;
            continue;
        }
        if let Some(new) = lifecycle(&line) {
            activity = new;
        }
    }
    Ok(activity)
}

type Cache = HashMap<PathBuf, (SystemTime, u64, Activity)>;

fn scan(cache: &mut Cache) -> Option<Snapshot> {
    let home = std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join(".codex")))?;
    let sql = c"SELECT t.id, COALESCE(NULLIF(t.name,''),NULLIF(t.title,''),'未命名对话'),
                       COALESCE(t.updated_at_ms,t.updated_at*1000) AS activity_time,
                       t.rollout_path
                FROM threads t
                WHERE t.archived=0 AND t.thread_source IN ('user','voice_chat')
                  AND t.originator IN ('Codex Desktop','codex_work_desktop')
                ORDER BY activity_time DESC,t.id";
    let rows = read_rows::<4>(&home.join("state_5.sqlite"), sql)?;
    let unread = read_rows::<1>(
        &home.join(".codex-global-state.sqlite"),
        c"SELECT value FROM settings WHERE scope='global' AND key='electron-thread-read-state-v1'",
    )
    .and_then(|rows| rows.into_iter().next())
    .map(|[value]| desktop_unread(&value))
    .unwrap_or_default();
    let mut snapshot = Snapshot::default();
    let mut next = Cache::new();
    for [id, title, time, path] in rows {
        if !valid_id(&id) {
            continue;
        }
        let mut path = PathBuf::from(path);
        // Codex compresses inactive histories. Only displayed rows need their terminal status.
        let compressed = !path.is_file() && snapshot.recent.len() < 5;
        if compressed {
            path = path.with_extension("jsonl.zst");
        }
        let mut activity = Activity::default();
        if let Ok(meta) = path.metadata() {
            if let Ok(modified) = meta.modified() {
                activity = match cache.get(&path) {
                    Some(&(t, n, p)) if t == modified && n == meta.len() => p,
                    _ if compressed => read_compressed_phase(&path).unwrap_or_default(),
                    _ => read_phase(&path).unwrap_or_default(),
                };
                next.insert(path, (modified, meta.len(), activity));
                if activity.phase == Phase::Running
                    && modified.elapsed().unwrap_or_default() >= Duration::from_secs(30 * 60)
                {
                    activity.phase = Phase::Silent;
                }
            }
        }
        snapshot.record(Thread {
            unread: unread.contains(&id),
            id,
            title,
            time: time.parse().unwrap_or_default(),
            activity,
        });
    }
    *cache = next;
    Some(snapshot)
}

fn desktop_unread(value: &str) -> std::collections::HashSet<String> {
    let mut ids = std::collections::HashSet::new();
    if let Ok(state) = serde_json::from_str::<serde_json::Value>(value) {
        if let Some(identities) = state["unreadByIdentity"].as_object() {
            for hosts in identities.values().filter_map(|v| v.as_object()) {
                for (_, threads) in hosts.iter().filter(|(key, _)| key.starts_with("local:")) {
                    ids.extend(
                        threads
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|v| v.as_str())
                            .filter(|id| valid_id(id))
                            .map(str::to_owned),
                    );
                }
            }
        }
    }
    ids
}

#[cfg(not(windows))]
fn read_rows<const N: usize>(_: &Path, _: &std::ffi::CStr) -> Option<Vec<[String; N]>> {
    None
}

#[cfg(windows)]
fn read_rows<const N: usize>(path: &Path, sql: &std::ffi::CStr) -> Option<Vec<[String; N]>> {
    use std::ffi::{c_char, c_int, c_void, CStr, CString};
    type Callback =
        unsafe extern "C" fn(*mut c_void, c_int, *mut *mut c_char, *mut *mut c_char) -> c_int;
    #[link(name = "winsqlite3")]
    extern "C" {
        fn sqlite3_open_v2(
            path: *const c_char,
            db: *mut *mut c_void,
            flags: c_int,
            vfs: *const c_char,
        ) -> c_int;
        fn sqlite3_exec(
            db: *mut c_void,
            sql: *const c_char,
            cb: Option<Callback>,
            ctx: *mut c_void,
            err: *mut *mut c_char,
        ) -> c_int;
        fn sqlite3_busy_timeout(db: *mut c_void, milliseconds: c_int) -> c_int;
        fn sqlite3_close(db: *mut c_void) -> c_int;
    }
    unsafe extern "C" fn collect<const N: usize>(
        data: *mut c_void,
        n: c_int,
        cols: *mut *mut c_char,
        _: *mut *mut c_char,
    ) -> c_int {
        if n as usize != N || cols.is_null() {
            return 1;
        }
        let row = std::array::from_fn(|i| {
            let value = unsafe { *cols.add(i) };
            if value.is_null() {
                String::new()
            } else {
                unsafe { CStr::from_ptr(value) }
                    .to_string_lossy()
                    .into_owned()
            }
        });
        unsafe { &mut *data.cast::<Vec<[String; N]>>() }.push(row);
        0
    }
    let path = CString::new(path.to_string_lossy().as_bytes()).ok()?;
    let mut db = std::ptr::null_mut();
    let mut rows = Vec::<[String; N]>::new();
    unsafe {
        let ok = sqlite3_open_v2(path.as_ptr(), &mut db, 1, std::ptr::null()) == 0
            && sqlite3_busy_timeout(db, 150) == 0
            && sqlite3_exec(
                db,
                sql.as_ptr(),
                Some(collect::<N>),
                (&mut rows as *mut Vec<[String; N]>).cast(),
                std::ptr::null_mut(),
            ) == 0;
        if !db.is_null() {
            sqlite3_close(db);
        }
        ok.then_some(rows)
    }
}
