//! 办公模式：工作台、快捷输入、演示保护和下班收尾。
//! 关闭时这里不接管任何界面，原有页面的行为保持不变。
pub mod call;
pub(crate) mod input;

use crate::app::{App, Cmd, Env, CALENDAR_PAGE, MAIL_PAGE, PH, PW, TODO_PAGE};
use crate::calendar_ui::{calendar_now, calendar_today, has_ended, JOIN_BLUE, JOIN_BLUE_HOVER};
use crate::extras::AlertSource;
use crate::model::TodoItem;
use crate::paint::{self, Card, H};
use crate::theme::{self, size, W};
use chrono::{Datelike, Duration, NaiveDate, Timelike};
use eframe::egui::{self, Color32, Rect, Vec2};
use std::sync::{atomic::{AtomicBool, Ordering::Relaxed}, Arc};

pub(crate) const RECAP_TITLE: &str = "演示保护已结束";
pub(crate) const WRAP_TITLE: &str = "准备下班了";
pub(crate) const ENDING_TITLE: &str = "会议快结束了";
pub(crate) const DEFAULT_HOTKEY: &str = "Ctrl+Shift+Space";
const MAX_MISSED: usize = 50;
const EDGE: f32 = 24.0;
const RESULTS: usize = 5;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Size { Compact, #[default] Standard, Full }

impl Size {
    pub const ALL: [Self; 3] = [Self::Compact, Self::Standard, Self::Full];
    pub fn key(self) -> &'static str { match self { Self::Compact => "compact", Self::Standard => "standard", Self::Full => "full" } }
    pub fn parse(key: &str) -> Self { Self::ALL.into_iter().find(|size| size.key() == key).unwrap_or_default() }
    pub(crate) fn label(self) -> &'static str {
        match self { Self::Compact => crate::tr!("小", "S"), Self::Standard => crate::tr!("中", "M"), Self::Full => crate::tr!("大", "L") }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum View { Work, Quick, Wrap, Recap }

#[derive(Clone, Debug)]
pub(crate) struct Missed { pub title: String, pub body: String, pub at: String }

#[derive(Clone, Debug, PartialEq)]
enum Action { New, Todo(usize), Event(crate::mail::Meeting), Clip(String), Mail(String, u32) }
struct Found { action: Action, kind: &'static str, text: String, note: String }

#[derive(Default)]
pub(crate) struct State {
    pub view: Option<View>,
    /// 快捷输入框是否正在接收文字；放开后岛仔按平时的规则收起。
    pub typing: bool,
    from_work: bool,
    focused: bool,
    pub query: String,
    selected: usize,
    pub manual: bool,
    /// 用户在通话中手动关掉了保护，本次通话内不再自动打开。
    dismissed: bool,
    pub call: Arc<AtomicBool>,
    watch: Option<Arc<AtomicBool>>,
    was_protecting: bool,
    pub missed: Vec<Missed>,
    pub capture_applied: bool,
    /// 正在进行的会议的起止时间，用于收起时的细进度线。
    pub meeting: Option<(i64, i64)>,
    ending: std::collections::HashSet<String>,
    checked: Option<f64>,
    /// 已交给系统注册的快捷键，变化时才重新注册。
    hotkey: Option<String>,
    pub hotkey_error: bool,
}

/// 一次性且未完成、日期是今天或更早的待办，时间不变挪到明天。返回挪动的数量。
pub(crate) fn postpone(items: &mut [TodoItem], today: NaiveDate) -> usize {
    let (now, next) = (today.format("%Y-%m-%d").to_string(), (today + Duration::days(1)).format("%Y-%m-%d").to_string());
    let mut moved = 0;
    for item in items.iter_mut().filter(|item| !item.is_repeating() && item.done_on.is_none()) {
        let Some(due) = item.due.as_mut().filter(|due| due.get(..10).is_some_and(|day| day <= now.as_str())) else { continue; };
        due.replace_range(..10, &next);
        item.reminded = false;
        moved += 1;
    }
    moved
}

fn clock_text(at: i64) -> String {
    chrono::DateTime::from_timestamp(at, 0).map_or(String::new(), |at| at.with_timezone(&chrono::Local).format("%H:%M").to_string())
}

/// 日期相对今天的说法：今天只写时间，其他写月日。
fn due_text(due: &str, today: &str) -> String {
    let (day, time) = (due.get(..10).unwrap_or(""), due.get(11..16).unwrap_or(""));
    if day == today { time.into() } else { format!("{} {time}", due.get(5..10).unwrap_or("").replace('-', "/")) }
}

impl App {
    // ---------- 状态 ----------
    pub(crate) fn office_view(&self) -> Option<View> { self.office.view }

    /// 办公界面的尺寸；没有接管面板时为 `None`。
    pub(crate) fn office_size(&self) -> Option<Vec2> {
        let (w, h) = match self.office.view? {
            View::Work => match self.settings.office_size {
                Size::Compact => (PW, 146.0),
                Size::Standard => (500.0, 252.0),
                Size::Full => (560.0, 340.0),
            },
            View::Quick => (500.0, 262.0),
            View::Wrap => (500.0, 270.0),
            View::Recap => (460.0, 250.0),
        };
        // 左右停靠的画布更窄，两侧还要留出肩部和投影。
        Some(Vec2::new(if self.side() { f32::min(w, 440.0) } else { w }, h))
    }

    pub(crate) fn panel_w(&self) -> f32 {
        #[cfg(windows)]
        if self.plugin_notice_detail_open() { return PW; }
        self.office_size().map_or(PW, |size| size.x)
    }

    pub fn office_protecting(&self) -> bool {
        self.settings.office_mode && (self.office.manual
            || self.settings.office_auto_protect && self.office.call.load(Relaxed) && !self.office.dismissed)
    }

    pub(crate) fn office_toggle_protection(&mut self) {
        let on = self.office_protecting();
        self.office.manual = !on;
        self.office.dismissed = on;
        self.say(if on { crate::tr!("演示保护已关闭", "Presentation guard off") }
            else { crate::tr!("演示保护已开启", "Presentation guard on") });
    }

    fn office_set(&mut self, view: Option<View>) {
        self.office.view = view;
        self.office.typing = view == Some(View::Quick);
        self.office.focused = false;
        self.office.selected = 0;
        self.office.query.clear();
        if !self.open { self.page_height.snap(self.expanded_height()); }
    }

    /// 悬停、点击、快捷键等「直接打开岛仔」的入口，办公模式下先看到工作台。
    pub(crate) fn office_open_default(&mut self) {
        #[cfg(windows)]
        let notice = self.plugin_notice_detail_open();
        #[cfg(not(windows))]
        let notice = false;
        let blocked = !self.settings.office_mode || notice || self.drag_hot || self.calendar.draft.is_some() || self.task_dialog.is_some();
        self.office_set(if blocked { None }
            else if !self.office_protecting() && !self.office.missed.is_empty() { Some(View::Recap) }
            else { Some(View::Work) });
    }

    pub(crate) fn office_open(&mut self, view: View) {
        self.office_set(Some(view));
        self.notice = None;
        self.hover_lock = false;
        self.leave_since = None;
        self.expand_page();
        self.forced_open_until = self.t + 4.0;
    }

    pub(crate) fn office_quick(&mut self) {
        if self.open && self.office.view == Some(View::Quick) { self.office_leave_quick(); return; }
        let from_work = self.open && self.office.view == Some(View::Work);
        self.cancel_edit();
        self.office_open(View::Quick);
        self.forced_open_until = 0.0;
        self.office.from_work = from_work;
    }

    /// 离开快捷输入：从工作台进来的回工作台，快捷键唤出的直接收起。
    pub(crate) fn office_leave_quick(&mut self) {
        self.office.typing = false;
        if !self.open { return; }
        if self.office.from_work { self.office_set(Some(View::Work)); } else { self.hover_lock = true; self.hotkey_waiting_for_mouse = false; }
    }

    // ---------- 每帧任务 ----------
    pub(crate) fn tick_office(&mut self, env: &Env) {
        if !self.open && self.office.view.is_some() && self.progress() < 0.03 { self.office_set(None); }
        if self.drag_hot && self.office.view.is_some() { self.office_set(None); }
        if !self.settings.office_mode {
            if self.office.view.is_some() { self.office_set(None); }
            self.office.manual = false;
            self.office.missed.clear();
            self.office.was_protecting = false;
            self.office.meeting = None;
            return;
        }
        if !self.office.call.load(Relaxed) { self.office.dismissed = false; }
        let protecting = self.office_protecting();
        if protecting != self.office.was_protecting {
            self.office.was_protecting = protecting;
            let count = self.office.missed.len();
            if !protecting && count > 0 {
                self.alert(RECAP_TITLE, crate::tr!("期间有 {count} 条消息，都替你留着", "{count} notifications were held for you"; count = count), 5, false);
            }
        }
        // 会议和收尾按秒检查即可。
        if self.office.checked.is_some_and(|at| (0.0..1.0).contains(&(self.t - at))) { return; }
        self.office.checked = Some(self.t);
        let (now, today) = (calendar_now(env), calendar_today(env));
        self.office.meeting = None;
        let mut nudge = None;
        if self.module_on(CALENDAR_PAGE) {
            let events: Vec<_> = self.calendar_entries(today).into_iter().filter(|entry| !entry.event.all_day).map(|entry| entry.event.clone()).collect();
            let running = events.iter().filter_map(|event| Some((event, event.end.filter(|end| event.start <= now && now < *end)?))).min_by_key(|(_, end)| *end);
            if let Some((event, end)) = running {
                self.office.meeting = Some((event.start, end));
                let key = format!("{}|{end}", crate::calendar::dedupe_key(event));
                if end - now <= 300 && end - event.start > 600 && !self.office.ending.contains(&key) {
                    let next = events.iter().filter(|next| next.start >= end - 60 && next.start <= end + 600).min_by_key(|next| next.start);
                    let left = (end - now + 59) / 60;
                    nudge = Some((key, next.map_or_else(
                        || crate::tr!("还有 {left} 分钟", "{left} min left"; left = left),
                        |next| crate::tr!("还有 {left} 分钟，接着是 {title}", "{left} min left, then {title}"; left = left, title = next.title))));
                }
            }
        }
        if let Some((key, body)) = nudge {
            self.office.ending.insert(key);
            self.alert(ENDING_TITLE, body, 5, false);
        }
        let minute = env.clock.get(..5).and_then(|clock| { let (h, m) = clock.split_once(':')?; Some(h.parse::<u32>().ok()? * 60 + m.parse::<u32>().ok()?) });
        let due = minute.is_some_and(|minute| (self.settings.office_off_work..self.settings.office_off_work + 120).contains(&minute));
        if self.settings.office_wrap && due && today.weekday().num_days_from_monday() < 5 && self.settings.office_wrap_day != env.today
            && !protecting && !self.fullscreen_hidden && !env.screen_locked && self.office.meeting.is_none() {
            self.settings.office_wrap_day = env.today.clone();
            self.settings.save();
            let left = self.todos.items.iter().filter(|item| item.scheduled_on(&env.today) && !item.done_for(&env.today)).count();
            self.alert(WRAP_TITLE, crate::tr!("还有 {left} 项没做完，花半分钟收个尾", "{left} open tasks. Take a moment to wrap up"; left = left), 5, false);
        }
    }

    /// 演示保护期间把会露出内容的消息收进清单。会议、系统状态和健康提醒照常。
    pub(crate) fn office_hold_alert(&mut self, alert: &crate::extras::Alert) -> bool {
        if !self.office_protecting() || alert.meeting.is_some() { return false; }
        if alert.source == AlertSource::Internal && alert.title != "新邮件" { return false; }
        self.office.missed.insert(0, Missed { title: alert.display_title().to_owned(), body: alert.display_body().into_owned(), at: chrono::Local::now().format("%H:%M").to_string() });
        self.office.missed.truncate(MAX_MISSED);
        true
    }

    pub fn office_capture_changed(&mut self, protecting: bool) -> bool {
        std::mem::replace(&mut self.office.capture_applied, protecting) != protecting
    }

    /// 需要重新注册时返回目标快捷键，内层 `None` 表示注销。
    pub fn office_hotkey_change(&mut self) -> Option<Option<String>> {
        let wanted = self.settings.office_mode.then(|| self.settings.office_hotkey.clone());
        if wanted == self.office.hotkey { return None; }
        self.office.hotkey = wanted.clone();
        Some(wanted)
    }

    pub fn office_hotkey_result(&mut self, applied: bool) { self.office.hotkey_error = !applied; }

    #[cfg(windows)]
    pub fn sync_office_watch(&mut self, ctx: &egui::Context) {
        let wanted = self.settings.office_mode && self.settings.office_auto_protect;
        if wanted && self.office.watch.is_none() {
            let enabled = Arc::new(AtomicBool::new(true));
            let ctx = ctx.clone();
            call::watch(enabled.clone(), self.office.call.clone(), move || ctx.request_repaint_of(egui::ViewportId::ROOT));
            self.office.watch = Some(enabled);
        } else if !wanted {
            if let Some(enabled) = self.office.watch.take() { enabled.store(false, Relaxed); self.office.call.store(false, Relaxed); }
        }
    }

    // ---------- 绘制 ----------
    /// 收起时贴着岛体下沿的会议进度。
    pub(crate) fn draw_meeting_line(&self, painter: &egui::Painter, panel: Rect, radius: f32, alpha: f32, now: i64) {
        let Some((start, end)) = self.office.meeting.filter(|(start, end)| end > start) else { return; };
        let share = ((now - start) as f32 / (end - start) as f32).clamp(0.0, 1.0);
        let inset = radius.min(panel.height() / 2.0) + 2.0;
        let line = if self.side() {
            Rect::from_min_max(egui::pos2(panel.center().x - 1.0, panel.bottom() - 5.0), egui::pos2(panel.center().x + 1.0, panel.bottom() - 3.0)).expand2(egui::vec2((panel.width() / 2.0 - 10.0).max(3.0), 0.0))
        } else {
            Rect::from_min_max(egui::pos2(panel.left() + inset, panel.bottom() - 4.0), egui::pos2(panel.right() - inset, panel.bottom() - 2.0))
        };
        if line.width() < 8.0 { return; }
        let color = if end - now <= 300 { Color32::from_rgb(255, 176, 64) } else { theme::LINK_SOFT };
        painter.rect_filled(line, 1.0, Color32::from_white_alpha(34).gamma_multiply(alpha));
        painter.rect_filled(Rect::from_min_size(line.min, egui::vec2(line.width() * share, line.height())), 1.0, color.gamma_multiply(alpha));
    }

    pub(crate) fn draw_office(&mut self, c: &Card, env: &Env, cmds: &mut Vec<Cmd>) {
        let (Some(view), Some(panel)) = (self.office.view, self.office_size()) else { return; };
        let title = match view {
            View::Work => crate::tr!("工作台", "Today"),
            View::Quick => crate::tr!("快捷输入", "Quick input"),
            View::Wrap => crate::tr!("下班收尾", "Wrap up"),
            View::Recap => crate::tr!("刚才的消息", "While you presented"),
        };
        c.centered_text(EDGE, 18.0, &c.fit(title, size::TITLE, W::Bold, panel.x / 2.0 - 96.0), size::TITLE, W::Bold, theme::WHITE, H::Left);
        let gear_x = panel.x - 25.0;
        let gear = c.hit(gear_x - 14.0, 4.0, 28.0, 28.0, "office-settings").on_hover_text(crate::tr!("办公模式设置", "Office mode settings"));
        let (hover, _) = c.hover_t(&gear);
        c.circle(gear_x, 18.0, 13.0, Color32::from_white_alpha((hover * 24.0) as u8));
        paint::gear(&c.scaled(gear_x, 18.0, 0.8), gear_x, 18.0, paint::mix(theme::GRAY, theme::WHITE, hover));
        if gear.clicked() {
            use crate::settings_search_focus::{Focus, Phase, Target};
            self.settings_tab = 0;
            self.open_settings();
            self.settings_search_focus = Some(Focus { page: 0, tab: 0, target: Target::OfficeMode, phase: Phase::Find });
        }
        match view {
            View::Work => self.draw_workbench(c, env, panel, cmds),
            View::Quick => self.draw_quick(c, env, panel, cmds),
            View::Wrap => self.draw_wrap(c, env, panel, cmds),
            View::Recap => self.draw_recap(c, panel),
        }
    }

    fn chip(&self, c: &Card, x: f32, y: f32, w: f32, label: &str, id: &str, active: bool) -> egui::Response {
        let (base, hover) = if active { (Color32::from_rgb(35, 77, 65), Color32::from_rgb(44, 94, 80)) } else { (theme::BTN, theme::BTN_HOVER) };
        let (response, inner) = paint::capsule(c, x, y, w, 24.0, id, base, hover);
        inner.centered_text(x + w / 2.0, y + 12.0, &inner.fit(label, 11.0, W::Semibold, w - 10.0), 11.0, W::Semibold, if active { Color32::from_rgb(181, 244, 220) } else { theme::WHITE }, H::Center);
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    }

    fn draw_workbench(&mut self, c: &Card, env: &Env, panel: Vec2, cmds: &mut Vec<Cmd>) {
        let mode = self.settings.office_size;
        let (top, bottom) = (40.0, panel.y - 42.0);
        let left_w = (panel.x - EDGE * 2.0 - 22.0) * 0.53;
        let right_x = EDGE + left_w + 22.0;
        let right_w = panel.x - EDGE - right_x;
        c.seg((right_x - 11.0, top + 4.0), (right_x - 11.0, bottom - 4.0), 0.6, Color32::from_gray(44));

        // 左：今天的安排
        let (now, today) = (calendar_now(env), calendar_today(env));
        let calendar_on = self.module_on(CALENDAR_PAGE);
        let events: Vec<(crate::mail::Meeting, Option<String>)> = if calendar_on {
            let mut events: Vec<_> = self.calendar_entries(today).into_iter().filter(|entry| !has_ended(entry.event, now))
                .map(|entry| (entry.event.clone(), entry.join.map(str::to_owned))).collect();
            events.sort_by_key(|(event, _)| (!event.all_day, event.start));
            // 空间小时先看有具体时间的安排。
            if mode == Size::Compact && events.iter().any(|(event, _)| !event.all_day) { events.retain(|(event, _)| !event.all_day); }
            events
        } else { Vec::new() };
        let row_h = if mode == Size::Full { 38.0 } else { 30.0 };
        let shown = (((bottom - top) / row_h) as usize).max(1);
        let list = if events.len() > shown { shown.saturating_sub(1).max(1) } else { shown };
        if events.is_empty() {
            let text = if calendar_on { crate::tr!("今天没有其他安排了", "Nothing else today") } else { crate::tr!("日程页面已关闭", "Calendar is off") };
            c.centered_text(EDGE, top + 14.0, text, size::BODY, W::Regular, theme::GRAY, H::Left);
        }
        let mut open_event = None;
        for (index, (event, join)) in events.iter().take(list).enumerate() {
            let y = top + index as f32 * row_h;
            let mid = y + row_h / 2.0;
            let running = !event.all_day && event.start <= now;
            let soon = running || !event.all_day && event.start - now <= 900;
            let row = c.hit(EDGE - 6.0, y, left_w + 12.0, row_h - 2.0, ("office-event", index)).on_hover_cursor(egui::CursorIcon::PointingHand);
            let (hover, _) = c.hover_t(&row);
            c.fill(EDGE - 6.0, y + 1.0, left_w + 12.0, row_h - 4.0, 8.0, Color32::from_white_alpha((hover * 18.0) as u8 + if running { 14 } else { 0 }));
            let time = if event.all_day { crate::tr!("全天", "All day").to_owned() } else { clock_text(event.start) };
            c.centered_text(EDGE, mid, &time, 11.0, W::Semibold, if soon { theme::WHITE } else { theme::GRAY }, H::Left);
            c.fill(EDGE + 38.0, mid - 9.0, 3.0, 18.0, 1.5, if soon { theme::LINK_SOFT } else { Color32::from_gray(84) });
            let mut right = EDGE + left_w;
            if let Some((link, label)) = join.as_deref().filter(|_| soon).and_then(|link| Some((link, crate::meeting_link::service(link)?.join_label()))) {
                // 窄一些的工作台把宽度留给会议名称。
                let label = if panel.x > 520.0 { label } else { crate::tr!("加入", "Join").into() };
                let w = c.text_w(&label, 10.5, W::Semibold) + 18.0;
                right -= w;
                let (button, inner) = paint::capsule(c, right, mid - 11.0, w, 22.0, &format!("office-join-{index}"), JOIN_BLUE, JOIN_BLUE_HOVER);
                inner.centered_text(right + w / 2.0, mid, &label, 10.5, W::Semibold, theme::WHITE, H::Center);
                if button.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { cmds.push(Cmd::OpenUrl(link.to_owned())); }
                right -= 8.0;
            } else if !event.all_day && (running || event.start - now < 3600) {
                let note = if running { event.end.map_or_else(|| crate::tr!("进行中", "Now").to_owned(), |end| crate::tr!("还剩 {n} 分", "{n} min left"; n = (end - now + 59) / 60)) }
                    else { crate::tr!("{n} 分钟后", "In {n} min"; n = (event.start - now + 59) / 60) };
                c.centered_text(right, mid, &note, 10.5, W::Regular, theme::LINK_SOFT, H::Right);
                right -= c.text_w(&note, 10.5, W::Regular) + 8.0;
            }
            let x = EDGE + 49.0;
            let title = c.fit(&event.title, 12.0, W::Semibold, right - x);
            if mode == Size::Full && !event.all_day {
                c.centered_text(x, mid - 7.5, &title, 12.0, W::Semibold, theme::WHITE, H::Left);
                let span = event.end.map_or_else(|| clock_text(event.start), |end| format!("{} – {}", clock_text(event.start), clock_text(end)));
                c.centered_text(x, mid + 8.5, &span, 10.5, W::Regular, theme::GRAY, H::Left);
            } else { c.centered_text(x, mid, &title, 12.0, W::Semibold, theme::WHITE, H::Left); }
            if row.clicked() { open_event = Some(event.clone()); }
        }
        if events.len() > list {
            let y = top + list as f32 * row_h;
            let label = crate::tr!("还有 {n} 场安排", "{n} more"; n = events.len() - list);
            if self.link(c, EDGE, y + 11.0, &label, "office-events-more") { open_event = None; self.open_calendar(None); return; }
        }
        if let Some(event) = open_event { self.open_calendar(Some(event)); return; }

        // 右：待办；空间够时下方留给未读
        let unread: Vec<(String, String, Option<(String, u32)>)> = if mode == Size::Full && !self.office_protecting() {
            let mails = self.mail_active().then(|| self.mail.recent.iter().take(3).map(|mail| (mail.from.clone(), mail.subject.clone(), Some((mail.account.clone(), mail.uid))))).into_iter().flatten();
            self.pending_messengers.iter().map(|unread| (unread.source.name().to_owned(), crate::tr!("有新消息", "New messages").to_owned(), None)).chain(mails).take(3).collect()
        } else { Vec::new() };
        let unread_h = if unread.is_empty() { 0.0 } else { 24.0 + unread.len() as f32 * 24.0 };
        let order: Vec<usize> = if self.module_on(TODO_PAGE) {
            self.todo_order(&self.today).into_iter().filter(|&i| { let item = &self.todos.items[i]; item.scheduled_on(&self.today) && !item.done_for(&self.today) }).collect()
        } else { Vec::new() };
        let task_h = 26.0;
        let room = (((bottom - top - unread_h) / task_h) as usize).max(1);
        let list = if order.len() > room { room.saturating_sub(1).max(1) } else { room };
        if order.is_empty() { c.centered_text(right_x, top + 14.0, crate::tr!("待办都清空了", "No open tasks"), size::BODY, W::Regular, theme::GRAY, H::Left); }
        let stamp = format!("{} {}", env.today, env.clock.get(..5).unwrap_or(""));
        let mut toggle = None;
        for (row, &index) in order.iter().take(list).enumerate() {
            let mid = top + row as f32 * task_h + task_h / 2.0;
            let item = &self.todos.items[index];
            let hit = c.hit(right_x - 4.0, mid - 12.0, right_w + 8.0, 24.0, ("office-todo", index)).on_hover_text(crate::tr!("标为完成", "Mark done")).on_hover_cursor(egui::CursorIcon::PointingHand);
            let (hover, _) = c.hover_t(&hit);
            c.ring_centered(right_x + 6.0, mid, 6.5, 1.3, paint::mix(Color32::from_gray(120), theme::SOFT_GREEN, hover));
            if hover > 0.02 { paint::check(&c.faded(hover * 0.8), right_x + 6.0, mid, 6.0, 1.0, 1.4, theme::SOFT_GREEN); }
            let mut right = right_x + right_w;
            if let Some(due) = item.due.as_deref() {
                let (text, late) = if item.is_repeating() { (due.get(11..16).unwrap_or("").to_owned(), false) } else { (due_text(due, &env.today), due < stamp.as_str()) };
                c.centered_text(right, mid, &text, 10.5, W::Regular, if late { Color32::from_rgb(255, 122, 110) } else { theme::GRAY }, H::Right);
                right -= c.text_w(&text, 10.5, W::Regular) + 8.0;
            }
            c.centered_text(right_x + 20.0, mid, &c.fit(&item.text, 12.0, W::Regular, right - right_x - 20.0), 12.0, W::Regular, theme::WHITE, H::Left);
            if hit.clicked() { toggle = Some(index); }
        }
        if order.len() > list && self.link(c, right_x, top + list as f32 * task_h + 11.0, &crate::tr!("还有 {n} 项待办", "{n} more"; n = order.len() - list), "office-todos-more") {
            self.show_page(TODO_PAGE);
            return;
        }
        if let Some(index) = toggle {
            let today = self.today.clone();
            self.todos.items[index].toggle(&today);
            self.todos.save();
            self.say(crate::tr!("已完成", "Done"));
        }
        if !unread.is_empty() {
            let y = bottom - unread_h;
            c.seg((right_x, y + 4.0), (right_x + right_w, y + 4.0), 0.6, Color32::from_gray(44));
            c.centered_text(right_x, y + 16.0, crate::tr!("消息与邮件", "Messages"), 10.5, W::Semibold, theme::GRAY, H::Left);
            for (row, (from, text, mail)) in unread.iter().enumerate() {
                let mid = y + 24.0 + row as f32 * 24.0 + 12.0;
                let hit = c.hit(right_x - 4.0, mid - 11.0, right_w + 8.0, 22.0, ("office-unread", row)).on_hover_cursor(egui::CursorIcon::PointingHand);
                let (hover, _) = c.hover_t(&hit);
                c.fill(right_x - 4.0, mid - 11.0, right_w + 8.0, 22.0, 6.0, Color32::from_white_alpha((hover * 18.0) as u8));
                let from = c.fit(from, 11.0, W::Semibold, right_w * 0.42);
                let w = c.text_w(&from, 11.0, W::Semibold) + 8.0;
                c.centered_text(right_x, mid, &from, 11.0, W::Semibold, theme::WHITE, H::Left);
                c.centered_text(right_x + w, mid, &c.fit(text, 11.0, W::Regular, right_w - w), 11.0, W::Regular, theme::GRAY, H::Left);
                if hit.clicked() {
                    if let Some(mail) = mail { self.show_page(MAIL_PAGE); self.mail.open_uid = Some(mail.clone()); }
                    else if let Some(unread) = self.pending_messengers.get(row).cloned() { cmds.push(Cmd::ViewMessenger(unread)); }
                    return;
                }
            }
        }

        // 底栏
        let y = panel.y - 34.0;
        let sizes_w = 72.0;
        let mut x = panel.x - EDGE - sizes_w;
        c.fill(x, y, sizes_w, 24.0, 12.0, theme::TRACK);
        for (index, option) in Size::ALL.into_iter().enumerate() {
            let left = x + index as f32 * sizes_w / 3.0;
            let hit = c.hit(left, y, sizes_w / 3.0, 24.0, ("office-size", index)).on_hover_cursor(egui::CursorIcon::PointingHand);
            let (hover, _) = c.hover_t(&hit);
            if option == mode { c.fill(left + 1.5, y + 1.5, sizes_w / 3.0 - 3.0, 21.0, 10.5, Color32::from_gray(76)); }
            c.centered_text(left + sizes_w / 6.0, y + 12.0, option.label(), 11.0, W::Semibold, paint::mix(theme::GRAY, theme::WHITE, if option == mode { 1.0 } else { hover }), H::Center);
            if hit.clicked() && option != mode { self.settings.office_size = option; self.settings.save(); }
        }
        let protecting = self.office_protecting();
        let roomy = panel.x > 460.0;
        for (label, tip, id) in [
            (crate::tr!("全部页面", "All pages"), crate::tr!("回到岛仔原来的页面", "Show the regular pages"), "office-pages"),
            (crate::tr!("收尾", "Wrap up"), crate::tr!("整理今天、顺延待办、生成日报", "Review the day and write a report"), "office-wrap"),
            (if protecting { crate::tr!("保护中", "Guarded") } else { crate::tr!("演示保护", "Guard") }, crate::tr!("截图和共享屏幕里隐藏岛仔，并暂存消息", "Hide Daozai from screen sharing and hold messages"), "office-guard"),
        ] {
            let label = match (roomy, id) { (false, "office-pages") => crate::tr!("页面", "Pages"), (false, "office-guard") if !protecting => crate::tr!("保护", "Guard"), _ => label };
            let w = c.text_w(label, 11.0, W::Semibold) + 20.0;
            x -= w + 6.0;
            if self.chip(c, x, y, w, label, id, id == "office-guard" && protecting).on_hover_text(tip).clicked() {
                match id {
                    "office-pages" => { self.office_set(None); self.page_t0 = self.t - 10.0; }
                    "office-wrap" => self.office_set(Some(View::Wrap)),
                    _ => self.office_toggle_protection(),
                }
                return;
            }
        }
        let field_w = x - 8.0 - EDGE;
        let field = c.hit(EDGE, y, field_w, 24.0, "office-add").on_hover_cursor(egui::CursorIcon::Text);
        let (hover, _) = c.hover_t(&field);
        c.fill(EDGE, y, field_w, 24.0, 12.0, paint::mix(theme::TRACK, theme::BTN_HOVER, hover));
        c.centered_text(EDGE + 11.0, y + 12.0, &c.fit(crate::tr!("＋ 记待办、搜索…", "＋ Add or search…"), 11.0, W::Regular, field_w - 20.0), 11.0, W::Regular, theme::GRAY, H::Left);
        if field.clicked() { self.office_quick(); }
    }

    fn link(&self, c: &Card, x: f32, y: f32, label: &str, id: &str) -> bool {
        let w = c.text_w(label, 10.5, W::Regular);
        let hit = c.hit(x - 4.0, y - 10.0, w + 8.0, 20.0, id).on_hover_cursor(egui::CursorIcon::PointingHand);
        let (hover, _) = c.hover_t(&hit);
        c.centered_text(x, y, label, 10.5, W::Regular, paint::mix(theme::GRAY, theme::WHITE, hover), H::Left);
        hit.clicked()
    }

    fn office_results(&self, env: &Env) -> Vec<Found> {
        let query = self.office.query.trim();
        let mut found = Vec::new();
        let clips = |filter: &str, limit: usize| -> Vec<Found> {
            if !self.clipboard_active() { return Vec::new(); }
            self.clipboard.lock().items.iter().filter(|clip| filter.is_empty() || clip.text.to_lowercase().contains(filter)).take(limit)
                .map(|clip| Found { action: Action::Clip(clip.text.clone()), kind: crate::tr!("剪贴板", "Clipboard"), text: crate::clipboard::preview(&clip.text.chars().take(200).collect::<String>()), note: clip.at.clone() }).collect()
        };
        if query.is_empty() { return clips("", RESULTS); }
        let now = calendar_now(env);
        let base = calendar_today(env).and_time(chrono::DateTime::from_timestamp(now, 0).map_or_else(Default::default, |at| at.with_timezone(&chrono::Local).time()));
        let draft = input::parse(query, base);
        if !draft.title.is_empty() && self.module_on(TODO_PAGE) {
            let note = draft.due.map_or_else(|| crate::tr!("不设时间", "No due time").to_owned(), |due| {
                let days = (due.date() - base.date()).num_days();
                let day = match days { 0 => crate::tr!("今天", "Today").to_owned(), 1 => crate::tr!("明天", "Tomorrow").to_owned(), 2 => crate::tr!("后天", "In 2 days").to_owned(),
                    _ => format!("{}/{} {}{}", due.month(), due.day(), crate::tr!("周", ""), crate::model::weekday_names()[due.weekday().num_days_from_monday() as usize]) };
                format!("{day} {:02}:{:02}", due.hour(), due.minute())
            });
            found.push(Found { action: Action::New, kind: crate::tr!("新待办", "New task"), text: draft.title, note });
        }
        let needle = query.to_lowercase();
        if self.module_on(TODO_PAGE) {
            found.extend(self.todos.items.iter().enumerate().filter(|(_, item)| !item.done_for(&self.today) && item.text.to_lowercase().contains(&needle)).take(2)
                .map(|(index, item)| Found { action: Action::Todo(index), kind: crate::tr!("待办", "Task"), text: item.text.clone(), note: item.due.as_deref().map_or(String::new(), |due| due_text(due, &env.today)) }));
        }
        if self.module_on(CALENDAR_PAGE) {
            let events = (0..14).flat_map(|shift| self.calendar_entries(calendar_today(env) + Duration::days(shift))).map(|entry| entry.event)
                .filter(|event| !has_ended(event, now) && event.title.to_lowercase().contains(&needle)).take(2);
            found.extend(events.map(|event| Found { action: Action::Event(event.clone()), kind: crate::tr!("日程", "Event"), text: event.title.clone(), note: event.at.clone() }));
        }
        if self.mail_active() && !self.office_protecting() {
            found.extend(self.mail.recent.iter().filter(|mail| mail.subject.to_lowercase().contains(&needle) || mail.from.to_lowercase().contains(&needle)).take(2)
                .map(|mail| Found { action: Action::Mail(mail.account.clone(), mail.uid), kind: crate::tr!("邮件", "Mail"), text: mail.subject.clone(), note: mail.from.clone() }));
        }
        found.extend(clips(&needle, 3));
        found.truncate(RESULTS);
        found
    }

    fn draw_quick(&mut self, c: &Card, env: &Env, panel: Vec2, cmds: &mut Vec<Cmd>) {
        c.fill(EDGE, 42.0, panel.x - EDGE * 2.0, 34.0, 10.0, theme::TRACK);
        let results = self.office_results(env);
        self.office.selected = self.office.selected.min(results.len().saturating_sub(1));
        let mut run = (self.office.typing && c.live && c.ui.input(|input| input.key_pressed(egui::Key::Enter)) && !c.ui.ctx().viewport(|viewport| viewport.ime_owns_keys)
            && !(self.office.query.trim().is_empty())).then_some(self.office.selected);
        for (index, row) in results.iter().enumerate() {
            let (y, w) = (84.0 + index as f32 * 28.0, panel.x - EDGE * 2.0);
            let hit = c.hit(EDGE, y, w, 27.0, ("office-result", index)).on_hover_cursor(egui::CursorIcon::PointingHand);
            let (hover, _) = c.hover_t(&hit);
            let selected = index == self.office.selected && !self.office.query.trim().is_empty();
            c.fill(EDGE, y, w, 27.0, 8.0, Color32::from_white_alpha(if selected { 30 } else { (hover * 18.0) as u8 }));
            c.centered_text(EDGE + 10.0, y + 13.5, row.kind, 10.5, W::Semibold, if matches!(row.action, Action::New) { theme::LINK_SOFT } else { theme::GRAY }, H::Left);
            let note = c.fit(&row.note, 10.5, W::Regular, 130.0);
            c.centered_text(EDGE + w - 10.0, y + 13.5, &note, 10.5, W::Regular, if matches!(row.action, Action::New) { theme::LINK_SOFT } else { theme::GRAY }, H::Right);
            let x = EDGE + 66.0;
            c.centered_text(x, y + 13.5, &c.fit(&row.text, 12.0, W::Regular, EDGE + w - 20.0 - c.text_w(&note, 10.5, W::Regular) - x), 12.0, W::Regular, theme::WHITE, H::Left);
            if hit.clicked() { run = Some(index); }
        }
        let empty = self.office.query.trim().is_empty();
        if results.is_empty() { c.centered_text(EDGE + 10.0, 98.0, if empty { crate::tr!("可以直接写时间，会自动识别", "Write the time and it is recognised") } else { crate::tr!("没有找到", "Nothing found") }, 11.5, W::Regular, theme::GRAY, H::Left); }
        let hint = if empty { crate::tr!("最近复制的内容，点一下再次复制", "Recent copies. Click to copy again") } else { crate::tr!("↑↓ 选择 · 回车确认 · Esc 返回", "↑↓ choose · Enter confirm · Esc back") };
        c.centered_text(EDGE, panel.y - 20.0, hint, 10.5, W::Regular, theme::DIM, H::Left);
        let Some(row) = run.and_then(|index| results.into_iter().nth(index)) else { return; };
        match row.action {
            Action::New => {
                let now = chrono::DateTime::from_timestamp(calendar_now(env), 0).map(|at| at.with_timezone(&chrono::Local).naive_local()).unwrap_or_default();
                let draft = input::parse(&self.office.query, now);
                let mut item = TodoItem::new(&draft.title);
                item.due = draft.due.map(|due| due.format("%Y-%m-%d %H:%M").to_string());
                self.todos.items.insert(0, item);
                self.todos.save();
                self.todo_first = 0;
                self.say(crate::tr!("已添加：{note}", "Added: {note}"; note = row.note));
                self.toast_below = true;
                self.office_leave_quick();
            }
            Action::Todo(index) => {
                self.show_page(TODO_PAGE);
                self.todo_first = self.todo_order(&self.today).iter().position(|&at| at == index).unwrap_or(0);
            }
            Action::Event(event) => self.open_calendar(Some(event)),
            Action::Mail(account, uid) => { self.show_page(MAIL_PAGE); self.mail.open_uid = Some((account, uid)); }
            Action::Clip(text) => { cmds.push(Cmd::Copy(text)); self.office_leave_quick(); }
        }
    }

    /// 输入框在面板画完后单独放置，和待办输入框一致。
    pub(crate) fn office_input(&mut self, ui: &mut egui::Ui, origin: egui::Pos2, cmds: &mut Vec<Cmd>) {
        let Some(panel) = self.office_size() else { return; };
        if !ui.ctx().viewport(|viewport| viewport.ime_owns_keys) {
            let (up, down) = ui.input_mut(|input| (input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp), input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown)));
            if up { self.office.selected = self.office.selected.saturating_sub(1); }
            if down { self.office.selected += 1; }
        }
        let rect = Rect::from_min_size(origin + Vec2::new(EDGE + 12.0, 42.0), Vec2::new(panel.x - EDGE * 2.0 - 24.0, 34.0));
        let before = self.office.query.clone();
        let edit = egui::TextEdit::singleline(&mut self.office.query).id(egui::Id::new("office-quick-input")).frame(false).margin(egui::Margin::ZERO)
            .vertical_align(egui::Align::Center).text_color(theme::WHITE).font(theme::font(13.5, W::Regular)).desired_width(rect.width())
            .hint_text(egui::RichText::new(crate::tr!("明天下午三点 交周报，或输入关键词搜索", "Add a task or search")).color(theme::DIM).font(theme::font(13.5, W::Regular)));
        let response = ui.put(rect, edit);
        if self.office.query != before { self.office.selected = 0; }
        if !self.office.focused {
            self.office.focused = true;
            response.request_focus();
            cmds.push(Cmd::Focus);
        } else if !response.has_focus() && ui.input(|input| input.viewport().focused != Some(false) && !input.pointer.any_down()) {
            // 单行输入框按回车会失去焦点，没有离开时继续输入。
            response.request_focus();
        }
    }

    /// 今天的完成情况：待办、会议、未完成、明天第一场。
    fn office_day(&self, env: &Env) -> (Vec<String>, Vec<crate::mail::Meeting>, Vec<String>, Option<crate::mail::Meeting>) {
        let (now, today) = (calendar_now(env), calendar_today(env));
        let todos_on = self.module_on(TODO_PAGE);
        let done = self.todos.items.iter().filter(|item| todos_on && item.done_on.as_deref().is_some_and(|day| day.starts_with(&env.today))).map(|item| item.text.clone()).collect();
        let open = self.todos.items.iter().filter(|item| todos_on && item.scheduled_on(&env.today) && !item.done_for(&env.today)
            && item.due.as_deref().is_none_or(|due| item.is_repeating() || due.get(..10).is_some_and(|day| day <= env.today.as_str()))).map(|item| item.text.clone()).collect();
        let day = |day| -> Vec<_> { if self.module_on(CALENDAR_PAGE) { self.calendar_entries(day).into_iter().map(|entry| entry.event.clone()).filter(|event| !event.all_day).collect() } else { Vec::new() } };
        let held = day(today).into_iter().filter(|event| has_ended(event, now)).collect();
        (done, held, open, day(today + Duration::days(1)).into_iter().min_by_key(|event| event.start))
    }

    pub(crate) fn office_report(&self, env: &Env) -> String {
        let (done, held, open, next) = self.office_day(env);
        let mut lines = vec![crate::tr!("{date} 日报", "Daily report {date}"; date = env.today)];
        let mut section = |title: &str, rows: Vec<String>| if !rows.is_empty() { lines.push(String::new()); lines.push(title.to_owned()); lines.extend(rows.into_iter().enumerate().map(|(i, row)| format!("{}. {row}", i + 1))); };
        section(crate::tr!("今天完成", "Done"), done);
        section(crate::tr!("参加会议", "Meetings"), held.iter().map(|event| format!("{} {}", clock_text(event.start), event.title)).collect());
        section(crate::tr!("待跟进", "Follow up"), open);
        section(crate::tr!("明天安排", "Tomorrow"), next.iter().map(|event| format!("{} {}", clock_text(event.start), event.title)).collect());
        lines.join("\n")
    }

    fn draw_wrap(&mut self, c: &Card, env: &Env, panel: Vec2, cmds: &mut Vec<Cmd>) {
        let (done, held, open, next) = self.office_day(env);
        let half = (panel.x - EDGE * 2.0 - 12.0) / 2.0;
        for (index, (value, label)) in [(done.len(), crate::tr!("项待办完成", "tasks done")), (held.len(), crate::tr!("场会议结束", "meetings held"))].into_iter().enumerate() {
            let x = EDGE + index as f32 * (half + 12.0);
            c.fill(x, 42.0, half, 42.0, 10.0, theme::CARD);
            c.centered_text(x + 14.0, 63.0, &value.to_string(), 22.0, W::Semibold, theme::WHITE, H::Left);
            c.centered_text(x + 22.0 + c.text_w(&value.to_string(), 22.0, W::Semibold), 65.0, label, 11.5, W::Regular, theme::GRAY, H::Left);
        }
        c.centered_text(EDGE, 101.0, if open.is_empty() { crate::tr!("今天的待办都做完了", "Everything for today is done") } else { crate::tr!("还没做完", "Still open") }, 11.0, W::Semibold, theme::GRAY, H::Left);
        let shown = if open.len() > 4 { 3 } else { 4 };
        for (index, text) in open.iter().take(shown).enumerate() {
            let y = 121.0 + index as f32 * 21.0;
            c.ring_centered(EDGE + 6.0, y, 4.5, 1.2, Color32::from_gray(120));
            c.centered_text(EDGE + 20.0, y, &c.fit(text, 12.0, W::Regular, panel.x - EDGE * 2.0 - 20.0), 12.0, W::Regular, theme::WHITE, H::Left);
        }
        if open.len() > shown { c.centered_text(EDGE + 20.0, 121.0 + shown as f32 * 21.0, &crate::tr!("另有 {n} 项", "{n} more"; n = open.len() - shown), 11.0, W::Regular, theme::GRAY, H::Left); }
        let tomorrow = next.map_or_else(|| crate::tr!("明天还没有安排", "Nothing scheduled tomorrow").to_owned(), |event| crate::tr!("明天第一场 {time} {title}", "First tomorrow: {time} {title}"; time = clock_text(event.start), title = event.title));
        c.centered_text(EDGE, panel.y - 55.0, &c.fit(&tomorrow, 11.5, W::Regular, panel.x - EDGE * 2.0), 11.5, W::Regular, theme::GRAY, H::Left);
        let y = panel.y - 36.0;
        let movable = { let mut copy = self.todos.items.clone(); postpone(&mut copy, calendar_today(env)) };
        let mut x = EDGE;
        for (label, id) in [(crate::tr!("复制日报", "Copy report"), "office-report"), (crate::tr!("到期的顺延到明天", "Move due tasks to tomorrow"), "office-postpone")] {
            if id == "office-postpone" && movable == 0 { continue; }
            let w = c.text_w(label, 11.0, W::Semibold) + 24.0;
            if self.chip(c, x, y, w, label, id, id == "office-report").clicked() {
                if id == "office-report" { cmds.push(Cmd::Copy(self.office_report(env))); }
                else {
                    let moved = postpone(&mut self.todos.items, calendar_today(env));
                    self.todos.save();
                    self.say(crate::tr!("已把 {moved} 项挪到明天", "Moved {moved} to tomorrow"; moved = moved));
                }
            }
            x += w + 8.0;
        }
        let back = crate::tr!("返回", "Back");
        let w = c.text_w(back, 11.0, W::Semibold) + 24.0;
        if self.chip(c, panel.x - EDGE - w, y, w, back, "office-back", false).clicked() { self.office_set(Some(View::Work)); }
    }

    fn draw_recap(&mut self, c: &Card, panel: Vec2) {
        let rows = ((panel.y - 84.0) / 34.0) as usize;
        for (index, missed) in self.office.missed.iter().take(rows).enumerate() {
            let y = 42.0 + index as f32 * 34.0;
            c.fill(EDGE, y, panel.x - EDGE * 2.0, 30.0, 8.0, theme::CARD);
            let title = c.fit(&missed.title, 11.5, W::Semibold, 110.0);
            c.centered_text(EDGE + 10.0, y + 15.0, &title, 11.5, W::Semibold, theme::WHITE, H::Left);
            c.centered_text(panel.x - EDGE - 10.0, y + 15.0, &missed.at, 10.5, W::Regular, theme::GRAY, H::Right);
            let x = EDGE + 20.0 + c.text_w(&title, 11.5, W::Semibold);
            c.centered_text(x, y + 15.0, &c.fit(&missed.body, 11.5, W::Regular, panel.x - EDGE - 52.0 - x), 11.5, W::Regular, theme::GRAY, H::Left);
        }
        let y = panel.y - 34.0;
        if self.office.missed.len() > rows { c.centered_text(EDGE, y + 12.0, &crate::tr!("另有 {n} 条", "{n} more"; n = self.office.missed.len() - rows), 11.0, W::Regular, theme::GRAY, H::Left); }
        let label = crate::tr!("都看过了", "Got it");
        let w = c.text_w(label, 11.0, W::Semibold) + 24.0;
        if self.chip(c, panel.x - EDGE - w, y, w, label, "office-seen", false).clicked() { self.office.missed.clear(); self.office_set(Some(View::Work)); }
    }

    pub(crate) fn office_toast_y(&self) -> Option<f32> { self.office_size().map(|size| (size.y - 66.0).max(PH - 60.0)) }
}
