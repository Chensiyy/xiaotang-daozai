//! 工作台：把日程、待办、文件、剪贴板和消息放在一个功能页里，另有快捷输入、演示保护和下班收尾。
//! 页面没有开启时，这里的提醒、快捷键和保护都不工作。
pub mod call;
pub(crate) mod input;

use crate::app::{App, Cmd, Env, CALENDAR_PAGE, MAIL_PAGE, OFFICE_PAGE, SHELF_PAGE, TODO_PAGE};
use crate::calendar_ui::{calendar_now, calendar_today, has_ended, JOIN_BLUE, JOIN_BLUE_HOVER};
use crate::extras::AlertSource;
use crate::mail::Meeting;
use crate::model::TodoItem;
use crate::paint::{self, Card, H};
use crate::theme::{self, W};
use chrono::{Datelike, Duration, NaiveDate, Timelike};
use eframe::egui::{self, Color32, Rect, Vec2};
use std::sync::{atomic::{AtomicBool, Ordering::Relaxed}, Arc};

pub(crate) const RECAP_TITLE: &str = "演示保护已结束";
pub(crate) const WRAP_TITLE: &str = "准备下班了";
pub(crate) const ENDING_TITLE: &str = "会议快结束了";
pub(crate) const DEFAULT_HOTKEY: &str = "Ctrl+Shift+Space";
const MAX_MISSED: usize = 50;
/// 正文左右留给翻页箭头。
const LEFT: f32 = 38.0;
const RIGHT: f32 = 381.0;
const WIDTH: f32 = RIGHT - LEFT;
const INPUT_Y: f32 = 36.0;
const INPUT_H: f32 = 25.0;
const TABS_Y: f32 = 67.0;
const BODY_Y: f32 = 95.0;
const ROW: f32 = 26.0;
const TILE: Vec2 = Vec2::new(WIDTH / 5.0, 74.0);

/// 工作台页面的高度。宽度和其他页面一致，切页时岛体不会左右跳。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Size { #[default] Standard, Full }

impl Size {
    pub const ALL: [Self; 2] = [Self::Standard, Self::Full];
    pub fn key(self) -> &'static str { match self { Self::Standard => "standard", Self::Full => "full" } }
    pub fn parse(key: &str) -> Self { Self::ALL.into_iter().find(|size| size.key() == key).unwrap_or_default() }
    pub(crate) fn height(self) -> f32 { match self { Self::Standard => 268.0, Self::Full => 346.0 } }
}

/// 盖住整页的二级内容，都带返回。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum View { Wrap, Recap }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Tab { #[default] Today, Tasks, Calendar, Shelf, Clips }

#[derive(Clone, Debug)]
pub(crate) struct Missed { pub title: String, pub body: String, pub at: String }

#[derive(Clone, Debug, PartialEq)]
enum Action { New, Todo(usize), Event(Meeting), Clip(String), Mail(String, u32) }
struct Found { action: Action, kind: &'static str, text: String, note: String }

/// 今天之后的安排在时间前带上日期。
struct EventRow { event: Meeting, join: Option<String>, day: NaiveDate }

#[derive(Default)]
pub(crate) struct State {
    pub view: Option<View>,
    pub tab: Tab,
    /// 输入框是否正在接收文字；放开后岛仔按平时的规则收起。
    pub typing: bool,
    focused: bool,
    pub query: String,
    selected: usize,
    first: usize,
    scroll_max: usize,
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
    pub fn office_on(&self) -> bool { self.module_on(OFFICE_PAGE) }

    pub fn office_protecting(&self) -> bool {
        self.office_on() && (self.office.manual
            || self.settings.office_auto_protect && self.office.call.load(Relaxed) && !self.office.dismissed)
    }

    pub(crate) fn office_toggle_protection(&mut self) {
        let on = self.office_protecting();
        self.office.manual = !on;
        self.office.dismissed = on;
        self.say(if on { crate::tr!("演示保护已关闭", "Presentation guard off") }
            else { crate::tr!("演示保护已开启", "Presentation guard on") });
    }

    pub(crate) fn focus_office_settings(&mut self) {
        use crate::settings_search_focus::{Focus, Phase, Target};
        self.settings_search_focus = Some(Focus { page: 0, tab: 0, target: Target::OfficeMode, phase: Phase::Find });
    }

    fn office_tab(&mut self, tab: Tab) {
        self.office.view = None;
        if self.office.tab != tab { self.office.tab = tab; self.office.first = 0; }
    }

    /// 页面已并入工作台时，改为打开工作台里对应的分栏。
    pub(crate) fn office_route(&mut self, page: usize) -> usize {
        if !self.settings.merged_into_office(page) { return page; }
        self.office_tab(match page { TODO_PAGE => Tab::Tasks, CALENDAR_PAGE => Tab::Calendar, _ => Tab::Shelf });
        OFFICE_PAGE
    }

    pub(crate) fn office_show_shelf(&mut self) {
        self.office_tab(Tab::Shelf);
        self.show_page(OFFICE_PAGE);
    }

    pub(crate) fn office_open(&mut self, view: View) {
        self.office.view = Some(view);
        self.hover_lock = false;
        self.leave_since = None;
        self.show_page(OFFICE_PAGE);
    }

    /// 快捷键：打开工作台并直接开始输入，再按一次收起。
    pub(crate) fn office_quick(&mut self) {
        if self.open && self.page == OFFICE_PAGE && self.office.typing {
            self.office_stop_typing();
            self.hover_lock = true;
            return;
        }
        self.cancel_edit();
        self.office.view = None;
        self.hover_lock = false;
        self.leave_since = None;
        self.show_page(OFFICE_PAGE);
        self.forced_open_until = 0.0;
        self.office_start_typing();
    }

    fn office_start_typing(&mut self) {
        self.office.typing = true;
        self.office.focused = false;
        self.office.selected = 0;
    }

    pub(crate) fn office_stop_typing(&mut self) {
        self.office.typing = false;
        self.office.query.clear();
        self.office.selected = 0;
    }

    /// 滚轮落在正文上时滚动当前分栏。
    pub(crate) fn office_scroll(&mut self, cursor: egui::Pos2) -> Option<(&mut usize, usize)> {
        let body = Rect::from_min_max(egui::pos2(LEFT - 4.0, BODY_Y), egui::pos2(RIGHT + 4.0, self.settings.office_size.height() - 16.0));
        (self.office.view.is_none() && body.contains(cursor)).then_some((&mut self.office.first, self.office.scroll_max))
    }

    // ---------- 每帧任务 ----------
    pub(crate) fn tick_office(&mut self, env: &Env) {
        if self.page != OFFICE_PAGE || !self.open && self.progress() < 0.03 { self.office.view = None; }
        if !self.open && self.office.typing { self.office_stop_typing(); }
        if !self.office_on() {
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
        let wanted = self.office_on().then(|| self.settings.office_hotkey.clone());
        if wanted == self.office.hotkey { return None; }
        self.office.hotkey = wanted.clone();
        Some(wanted)
    }

    pub fn office_hotkey_result(&mut self, applied: bool) { self.office.hotkey_error = !applied; }

    #[cfg(windows)]
    pub fn sync_office_watch(&mut self, ctx: &egui::Context) {
        let wanted = self.office_on() && self.settings.office_auto_protect;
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
        // 下沿有积雪或水面时抬高一点，进度仍然看得清。
        let line = if matches!(self.effective_skin(), crate::model::Skin::Snow | crate::model::Skin::Rain) { line.translate(egui::vec2(0.0, -2.5)) } else { line };
        let color = if end - now <= 300 { Color32::from_rgb(255, 176, 64) } else { theme::LINK_SOFT };
        painter.rect_filled(line, 1.0, Color32::from_white_alpha(34).gamma_multiply(alpha));
        painter.rect_filled(Rect::from_min_size(line.min, egui::vec2(line.width() * share, line.height())), 1.0, color.gamma_multiply(alpha));
    }

    fn chip(&self, c: &Card, x: f32, y: f32, w: f32, label: &str, id: &str, active: bool) -> egui::Response {
        let (base, hover) = if active { (Color32::from_rgb(35, 77, 65), Color32::from_rgb(44, 94, 80)) } else { (theme::BTN, theme::BTN_HOVER) };
        let (response, inner) = paint::capsule(c, x, y, w, 24.0, id, base, hover);
        inner.centered_text(x + w / 2.0, y + 12.0, &inner.fit(label, 11.0, W::Semibold, w - 10.0), 11.0, W::Semibold, if active { Color32::from_rgb(181, 244, 220) } else { theme::WHITE }, H::Center);
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    }

    fn text(&self, c: &Card, x: f32, y: f32, text: &str, size: f32, color: Color32, align: H) { c.centered_text(x, y, text, size, W::Regular, color, align); }

    fn office_tabs(&self) -> Vec<(Tab, &'static str)> {
        let shelf = self.module_on(SHELF_PAGE);
        [
            (Tab::Today, crate::tr!("今天", "Today"), true), (Tab::Tasks, crate::tr!("待办", "Tasks"), self.module_on(TODO_PAGE)),
            (Tab::Calendar, crate::tr!("日程", "Events"), self.module_on(CALENDAR_PAGE)), (Tab::Shelf, crate::tr!("置物架", "Shelf"), shelf),
            (Tab::Clips, crate::tr!("剪贴板", "Clips"), shelf),
        ].into_iter().filter(|(.., on)| *on).map(|(tab, label, _)| (tab, label)).collect()
    }

    pub(crate) fn page_office(&mut self, c: &Card, env: &Env, cmds: &mut Vec<Cmd>) {
        let height = self.settings.office_size.height();
        match self.office.view {
            Some(View::Wrap) => return self.draw_wrap(c, env, height, cmds),
            Some(View::Recap) => return self.draw_recap(c, height),
            None => {}
        }
        let tabs = self.office_tabs();
        if !tabs.iter().any(|(tab, _)| *tab == self.office.tab) { self.office_tab(Tab::Today); }
        self.office_input_row(c, cmds);
        let searching = !self.office.query.trim().is_empty();
        self.office_tab_row(c, env, &tabs, searching);
        let bottom = height - 16.0;
        if self.office.tab == Tab::Today { self.office.first = 0; }
        self.office.scroll_max = 0;
        if searching { return self.draw_results(c, env, bottom, cmds); }
        match self.office.tab {
            Tab::Today => self.draw_today(c, env, bottom, cmds),
            Tab::Tasks => self.draw_tasks(c, env, bottom),
            Tab::Calendar => self.draw_events(c, env, bottom, cmds),
            Tab::Shelf => self.draw_shelf(c, bottom, cmds),
            Tab::Clips => self.draw_clips(c, bottom, cmds),
        }
    }

    /// 第一行：输入框，右侧跟着当前分栏给出一个动作。
    fn office_input_row(&mut self, c: &Card, cmds: &mut Vec<Cmd>) {
        let mid = INPUT_Y + INPUT_H / 2.0;
        let mut right = RIGHT;
        let action = match self.office.tab {
            _ if self.office.typing => None,
            Tab::Calendar => Some((crate::tr!("＋ 日程", "＋ Event"), "office-new-event")),
            Tab::Shelf => Some((crate::tr!("＋ 文件", "＋ Files"), "office-new-file")),
            _ => None,
        };
        if let Some((label, id)) = action {
            let w = c.text_w(label, 11.0, W::Semibold) + 20.0;
            right -= w;
            if self.chip(c, right, INPUT_Y + 0.5, w, label, id, false).clicked() {
                if id == "office-new-file" { cmds.push(Cmd::AddFiles); } else { self.open_calendar_editor(None); }
                return;
            }
            right -= 6.0;
        }
        let w = right - LEFT;
        c.fill(LEFT, INPUT_Y, w, INPUT_H, 8.0, theme::TRACK);
        if self.office.typing {
            c.stroke(LEFT, INPUT_Y, w, INPUT_H, 8.0, 1.0, paint::alpha(theme::BLUE, 0.65));
            // 清空并回到原来的分栏。
            let close = c.hit(right - 25.0, INPUT_Y, 25.0, INPUT_H, "office-clear").on_hover_text(crate::tr!("清空并返回（Esc）", "Clear and go back (Esc)")).on_hover_cursor(egui::CursorIcon::PointingHand);
            let (hover, _) = c.hover_t(&close);
            c.circle(right - 13.0, mid, 7.5, Color32::from_white_alpha(26 + (hover * 30.0) as u8));
            paint::close(c, right - 13.0, mid, 2.5, theme::WHITE);
            if close.clicked() { self.office_stop_typing(); }
        } else {
            let field = c.hit(LEFT, INPUT_Y, w, INPUT_H, "office-add").on_hover_cursor(egui::CursorIcon::Text);
            let (hover, _) = c.hover_t(&field);
            c.fill(LEFT, INPUT_Y, w, INPUT_H, 8.0, Color32::from_white_alpha((hover * 16.0) as u8));
            paint::plus(c, LEFT + 13.0, mid, 5.0, theme::LINK_SOFT, Color32::BLACK);
            self.text(c, LEFT + 25.0, mid, &c.fit(crate::tr!("记待办，或搜索日程、文件夹、复制过的内容", "Add a task, or search everything"), 11.5, W::Regular, w - 34.0), 11.5, theme::GRAY, H::Left);
            if field.clicked() { self.office_start_typing(); }
        }
    }

    fn office_tab_row(&mut self, c: &Card, env: &Env, tabs: &[(Tab, &'static str)], searching: bool) {
        let mid = TABS_Y + 11.0;
        let mut x = LEFT;
        let mut chosen = None;
        for &(tab, label) in tabs {
            let on = self.office.tab == tab && !searching;
            // 今天还剩几项，跟在分栏名后面。
            let count = match tab { Tab::Tasks => self.open_todos(&env.today).len(), Tab::Calendar => self.day_events(calendar_today(env), calendar_now(env)).len(), _ => 0 };
            let count = if count == 0 { String::new() } else { count.min(99).to_string() };
            let name = c.text_w(label, 11.5, W::Semibold);
            let extra = if count.is_empty() { 0.0 } else { c.text_w(&count, 10.0, W::Semibold) + 4.0 };
            let w = name + extra + 14.0;
            let hit = c.hit(x, TABS_Y, w, 22.0, ("office-tab", tab)).on_hover_cursor(egui::CursorIcon::PointingHand);
            let (hover, _) = c.hover_t(&hit);
            c.fill(x, TABS_Y, w, 22.0, 11.0, if on { Color32::from_gray(68) } else { Color32::from_white_alpha((hover * 20.0) as u8) });
            c.centered_text(x + 7.0, mid, label, 11.5, W::Semibold, if on { theme::WHITE } else { paint::mix(theme::GRAY, theme::WHITE, hover) }, H::Left);
            c.centered_text(x + 11.0 + name, mid + 0.5, &count, 10.0, W::Semibold, theme::LINK_SOFT, H::Left);
            if hit.clicked() { chosen = Some(tab); }
            x += w + 1.0;
        }
        if let Some(tab) = chosen { self.office_stop_typing(); self.office_tab(tab); }
        let protecting = self.office_protecting();
        let mut right = RIGHT;
        for (label, tip, id) in [
            (crate::tr!("收尾", "Wrap up"), crate::tr!("整理今天、顺延待办、生成日报", "Review the day and write a report"), "office-wrap"),
            (if protecting { crate::tr!("保护中", "Guarded") } else { crate::tr!("保护", "Guard") }, crate::tr!("截图和共享屏幕里隐藏岛仔，并暂存消息", "Hide Daozai from screen sharing and hold messages"), "office-guard"),
        ] {
            let w = c.text_w(label, 11.0, W::Semibold) + 17.0;
            right -= w;
            if self.chip(c, right, TABS_Y - 1.0, w, label, id, id == "office-guard" && protecting).on_hover_text(tip).clicked() {
                self.office_stop_typing();
                if id == "office-wrap" { self.office.view = Some(View::Wrap); } else { self.office_toggle_protection(); }
            }
            right -= 5.0;
        }
    }

    fn row_hover(&self, c: &Card, y: f32, h: f32, id: impl std::hash::Hash, base: u8) -> egui::Response {
        let hit = c.hit(LEFT - 4.0, y, WIDTH + 8.0, h, id);
        let (hover, _) = c.hover_t(&hit);
        c.fill(LEFT - 4.0, y + 1.0, WIDTH + 8.0, h - 2.0, 7.0, Color32::from_white_alpha(base + (hover * 16.0) as u8));
        hit
    }

    /// 右侧细滚动条，只在内容放不下时出现。
    fn office_scrollbar(&mut self, c: &Card, bottom: f32, total: usize, visible: usize) {
        self.office.scroll_max = total.saturating_sub(visible);
        self.office.first = self.office.first.min(self.office.scroll_max);
        if self.office.scroll_max == 0 { return; }
        let track = bottom - BODY_Y - 4.0;
        let thumb = (track * visible as f32 / total as f32).max(14.0);
        let y = BODY_Y + 2.0 + (track - thumb) * self.office.first as f32 / self.office.scroll_max as f32;
        c.fill(RIGHT + 7.0, BODY_Y + 2.0, 2.5, track, 1.25, Color32::from_white_alpha(14));
        c.fill(RIGHT + 7.0, y, 2.5, thumb, 1.25, Color32::from_white_alpha(70));
    }

    fn office_empty(&self, c: &Card, bottom: f32, title: &str, hint: &str) {
        let mid = (BODY_Y + bottom) / 2.0;
        c.centered_text((LEFT + RIGHT) / 2.0, mid - 9.0, title, 12.5, W::Semibold, theme::WHITE, H::Center);
        self.text(c, (LEFT + RIGHT) / 2.0, mid + 10.0, &c.fit(hint, 11.0, W::Regular, WIDTH), 11.0, theme::GRAY, H::Center);
    }

    fn day_events(&self, day: NaiveDate, now: i64) -> Vec<EventRow> {
        let mut events: Vec<_> = self.calendar_entries(day).into_iter().filter(|entry| !has_ended(entry.event, now))
            .map(|entry| EventRow { event: entry.event.clone(), join: entry.join.map(str::to_owned), day }).collect();
        events.sort_by_key(|row| (!row.event.all_day, row.event.start));
        events
    }

    fn event_row(&mut self, c: &Card, env: &Env, y: f32, index: usize, row: &EventRow, cmds: &mut Vec<Cmd>) {
        let (now, today, event, mid) = (calendar_now(env), calendar_today(env), &row.event, y + ROW / 2.0);
        let running = !event.all_day && event.start <= now;
        let soon = running || !event.all_day && event.start - now <= 900;
        let local = self.calendar.local.iter().any(|entry| entry.event.uid == event.uid);
        let hit = self.row_hover(c, y, ROW, ("office-event", index), if running { 14 } else { 0 });
        let time = if event.all_day { crate::tr!("全天", "All day").to_owned() } else { clock_text(event.start) };
        let days = (row.day - today).num_days();
        let time = match days { 0 => time, 1 => crate::tr!("明天 {time}", "Tmrw {time}"; time = time), _ => format!("{}/{} {time}", row.day.month(), row.day.day()) };
        let ink = if soon { theme::WHITE } else { theme::GRAY };
        c.centered_text(LEFT, mid, &time, 11.0, W::Semibold, ink, H::Left);
        let bar = LEFT + if self.office.tab == Tab::Calendar { 72.0 } else { 42.0 };
        c.fill(bar, mid - 7.5, 3.0, 15.0, 1.5, if soon { theme::LINK_SOFT } else { Color32::from_gray(84) });
        let mut right = RIGHT;
        if let Some((link, label)) = row.join.as_deref().filter(|_| soon).and_then(|link| Some((link, crate::meeting_link::service(link)?.join_label()))) {
            let w = c.text_w(&label, 10.5, W::Semibold) + 18.0;
            right -= w;
            let (button, inner) = paint::capsule(c, right, mid - 10.0, w, 20.0, &format!("office-join-{index}"), JOIN_BLUE, JOIN_BLUE_HOVER);
            inner.centered_text(right + w / 2.0, mid, &label, 10.5, W::Semibold, theme::WHITE, H::Center);
            if button.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { cmds.push(Cmd::OpenUrl(link.to_owned())); return; }
            right -= 8.0;
        }
        let note = if event.all_day || days != 0 { None }
            else if running { event.end.map(|end| crate::tr!("还剩 {n} 分", "{n} min left"; n = (end - now + 59) / 60)) }
            else if event.start - now < 3600 { Some(crate::tr!("{n} 分钟后", "In {n} min"; n = (event.start - now + 59) / 60)) } else { None };
        let (note, tone) = note.map_or_else(|| (event.end.filter(|_| !event.all_day).map_or(String::new(), |end| crate::tr!("到 {time}", "to {time}"; time = clock_text(end))), theme::DIM), |note| (note, theme::LINK_SOFT));
        self.text(c, right, mid, &note, 10.5, tone, H::Right);
        right -= c.text_w(&note, 10.5, W::Regular) + 8.0;
        c.centered_text(bar + 10.0, mid, &c.fit(&event.title, 12.0, W::Semibold, right - bar - 10.0), 12.0, W::Semibold, theme::WHITE, H::Left);
        let hit = if local { hit.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(crate::tr!("{title}\n点击修改", "{title}\nClick to edit"; title = event.title)) } else { hit.on_hover_text(&event.title) };
        if hit.clicked() && local { let uid = event.uid.clone(); self.open_calendar_editor(Some(&uid)); }
    }

    fn todo_row(&mut self, c: &Card, env: &Env, y: f32, index: usize) {
        let mid = y + ROW / 2.0;
        let item = self.todos.items[index].clone();
        let done = item.done_for(&env.today);
        let row = self.row_hover(c, y, ROW, ("office-todo", index), 0).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(crate::tr!("{text}\n点击修改内容和提醒", "{text}\nClick to edit"; text = item.text));
        let check = c.hit(LEFT - 4.0, y, 24.0, ROW, ("office-check", index)).on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(if done { crate::tr!("取消完成", "Mark incomplete") } else { crate::tr!("标为完成", "Mark done") });
        let (hover, _) = c.hover_t(&check);
        if done { c.circle(LEFT + 7.0, mid, 6.0, theme::SOFT_GREEN); paint::check(c, LEFT + 7.0, mid, 6.0, 1.0, 1.4, Color32::BLACK); }
        else {
            c.ring_centered(LEFT + 7.0, mid, 6.0, 1.3, paint::mix(Color32::from_gray(120), theme::SOFT_GREEN, hover));
            if hover > 0.02 { paint::check(&c.faded(hover * 0.8), LEFT + 7.0, mid, 6.0, 1.0, 1.4, theme::SOFT_GREEN); }
        }
        let mut right = RIGHT;
        if let Some(due) = item.due.as_deref() {
            let stamp = format!("{} {}", env.today, env.clock.get(..5).unwrap_or(""));
            let (text, late) = if item.is_repeating() { (format!("{} {}", crate::model::repeat_label(item.repeat), due.get(11..16).unwrap_or("")), false) } else { (due_text(due, &env.today), !done && due < stamp.as_str()) };
            self.text(c, right, mid, &text, 10.5, if late { Color32::from_rgb(255, 122, 110) } else { theme::GRAY }, H::Right);
            right -= c.text_w(&text, 10.5, W::Regular) + 8.0;
        }
        self.text(c, LEFT + 21.0, mid, &c.fit(&item.text, 12.0, W::Regular, right - LEFT - 21.0), 12.0, if done { theme::DIM } else { theme::WHITE }, H::Left);
        if check.clicked() {
            let today = env.today.clone();
            self.todos.items[index].toggle(&today);
            self.todos.save();
            self.say(if done { crate::tr!("已恢复", "Restored") } else { crate::tr!("已完成", "Done") });
        } else if row.clicked() { self.open_task_dialog(index); }
    }

    fn open_todos(&self, today: &str) -> Vec<usize> {
        if !self.module_on(TODO_PAGE) { return Vec::new(); }
        self.todo_order(today).into_iter().filter(|&i| { let item = &self.todos.items[i]; item.scheduled_on(today) && !item.done_for(today) }).collect()
    }

    /// 今天：接下来的安排、待办和未读消息，从上到下排满一页。
    fn draw_today(&mut self, c: &Card, env: &Env, bottom: f32, cmds: &mut Vec<Cmd>) {
        let mut rows = ((bottom - BODY_Y) / ROW) as usize;
        let mut y = BODY_Y;
        if !self.office_protecting() && !self.office.missed.is_empty() {
            let hit = self.row_hover(c, y, ROW, "office-missed", 12).on_hover_cursor(egui::CursorIcon::PointingHand);
            c.centered_text(LEFT, y + ROW / 2.0, &crate::tr!("演示期间留了 {n} 条消息", "{n} messages held while you presented"; n = self.office.missed.len()), 12.0, W::Semibold, theme::WHITE, H::Left);
            self.text(c, RIGHT, y + ROW / 2.0, crate::tr!("查看 ›", "View ›"), 11.0, theme::LINK_SOFT, H::Right);
            if hit.clicked() { self.office.view = Some(View::Recap); return; }
            y += ROW;
            rows -= 1;
        }
        let events = if self.module_on(CALENDAR_PAGE) { self.day_events(calendar_today(env), calendar_now(env)) } else { Vec::new() };
        let todos = self.open_todos(&env.today);
        let unread: Vec<(String, String, Option<(String, u32)>)> = if self.office_protecting() { Vec::new() } else {
            let mails = self.mail_active().then(|| self.mail.recent.iter().take(2).map(|mail| (mail.from.clone(), mail.subject.clone(), Some((mail.account.clone(), mail.uid))))).into_iter().flatten();
            self.pending_messengers.iter().map(|unread| (unread.source.name().to_owned(), crate::tr!("有新消息", "New messages").to_owned(), None)).chain(mails).collect()
        };
        // 消息最多占两行；安排和待办各拿一半，一边不够时让给另一边。
        let mail_rows = unread.len().min(if rows > 6 { 2 } else { 1 });
        let room = rows - mail_rows;
        let event_rows = events.len().max(1).min((room / 2).max(room.saturating_sub(todos.len().max(1))));
        let todo_rows = todos.len().max(1).min(room - event_rows);
        if events.is_empty() {
            self.text(c, LEFT, y + ROW / 2.0, if self.module_on(CALENDAR_PAGE) { crate::tr!("今天没有其他安排了", "Nothing else today") } else { crate::tr!("日程页面已关闭", "Calendar is off") }, 11.5, theme::GRAY, H::Left);
        }
        for (index, row) in events.iter().take(event_rows).enumerate() { self.event_row(c, env, y + index as f32 * ROW, index, row, cmds); }
        y += event_rows as f32 * ROW;
        c.seg((LEFT, y), (RIGHT, y), 0.6, Color32::from_gray(48));
        if todos.is_empty() { self.text(c, LEFT, y + ROW / 2.0, crate::tr!("待办都清空了", "No open tasks"), 11.5, theme::GRAY, H::Left); }
        for (row, &index) in todos.iter().take(todo_rows).enumerate() { self.todo_row(c, env, y + row as f32 * ROW, index); }
        y += todo_rows as f32 * ROW;
        if mail_rows > 0 { c.seg((LEFT, y), (RIGHT, y), 0.6, Color32::from_gray(48)); }
        for (row, (from, text, mail)) in unread.iter().take(mail_rows).enumerate() {
            let mid = y + row as f32 * ROW + ROW / 2.0;
            let hit = self.row_hover(c, mid - ROW / 2.0, ROW, ("office-unread", row), 0).on_hover_cursor(egui::CursorIcon::PointingHand);
            let from = c.fit(from, 11.5, W::Semibold, WIDTH * 0.35);
            let w = c.text_w(&from, 11.5, W::Semibold) + 9.0;
            c.centered_text(LEFT, mid, &from, 11.5, W::Semibold, theme::WHITE, H::Left);
            self.text(c, LEFT + w, mid, &c.fit(text, 11.5, W::Regular, WIDTH - w), 11.5, theme::GRAY, H::Left);
            if hit.clicked() {
                if let Some(mail) = mail { self.show_page(MAIL_PAGE); self.mail.open_uid = Some(mail.clone()); }
                else if let Some(unread) = self.pending_messengers.get(row).cloned() { cmds.push(Cmd::ViewMessenger(unread)); }
                return;
            }
        }
    }

    fn draw_tasks(&mut self, c: &Card, env: &Env, bottom: f32) {
        // 未完成在前，已完成沉底；CalDAV 待办只读，接在最后。
        let order = self.todo_order(&env.today);
        let synced: Vec<_> = self.synced_tasks().map(|task| task.title.clone()).collect();
        let (total, visible) = (order.len() + synced.len(), ((bottom - BODY_Y) / ROW) as usize);
        self.office_scrollbar(c, bottom, total, visible);
        if total == 0 { return self.office_empty(c, bottom, crate::tr!("还没有待办", "No tasks yet"), crate::tr!("在上面写一句，比如「明天下午三点 交周报」", "Type one above, such as \"Submit report tomorrow 3pm\"")); }
        for row in 0..visible.min(total) {
            let (index, y) = (self.office.first + row, BODY_Y + row as f32 * ROW);
            if let Some(&item) = order.get(index) { self.todo_row(c, env, y, item); }
            else {
                c.circle(LEFT + 7.0, y + ROW / 2.0, 2.4, Color32::from_gray(110));
                self.text(c, LEFT + 21.0, y + ROW / 2.0, &c.fit(&synced[index - order.len()], 12.0, W::Regular, WIDTH - 80.0), 12.0, theme::WHITE, H::Left);
                self.text(c, RIGHT, y + ROW / 2.0, crate::tr!("同步 · 只读", "Synced"), 10.0, theme::DIM, H::Right);
            }
        }
    }

    fn draw_events(&mut self, c: &Card, env: &Env, bottom: f32, cmds: &mut Vec<Cmd>) {
        let (now, today) = (calendar_now(env), calendar_today(env));
        let mut seen = std::collections::HashSet::new();
        // 跨天的安排只在第一天出现一次。
        let events: Vec<_> = (0..14).flat_map(|shift| self.day_events(today + Duration::days(shift), now)).filter(|row| seen.insert((row.event.uid.clone(), row.event.start))).collect();
        let visible = ((bottom - BODY_Y) / ROW) as usize;
        self.office_scrollbar(c, bottom, events.len(), visible);
        if events.is_empty() { return self.office_empty(c, bottom, crate::tr!("两周内没有安排", "Nothing in the next two weeks"), crate::tr!("右上角可以新建，也可以在设置里连接日历", "Create one above, or connect a calendar in settings")); }
        for (row, event) in events.iter().skip(self.office.first).take(visible).enumerate() { self.event_row(c, env, BODY_Y + row as f32 * ROW, row, event, cmds); }
    }

    fn draw_shelf(&mut self, c: &Card, bottom: f32, cmds: &mut Vec<Cmd>) {
        let (total, visible) = (self.shelf.items.len().div_ceil(5), (((bottom - BODY_Y) / TILE.y) as usize).max(1));
        self.office_scrollbar(c, bottom, total, visible);
        if total == 0 {
            c.dashed(LEFT, BODY_Y + 2.0, WIDTH, bottom - BODY_Y - 6.0, 12.0, 1.2, Color32::from_gray(70), 0.0);
            return self.office_empty(c, bottom, crate::tr!("把文件拖到这儿", "Drop files here"), crate::tr!("只记位置，不复制文件 · 点一下打开", "Stores file paths · Click to open"));
        }
        let start = self.office.first * 5;
        let shown: Vec<_> = self.shelf.items.iter().skip(start).take(visible * 5).cloned().collect();
        self.icons.retain(&shown);
        for (index, path) in shown.iter().enumerate() {
            let (x, y) = (LEFT + (index % 5) as f32 * TILE.x, BODY_Y + (index / 5) as f32 * TILE.y);
            let cx = x + TILE.x / 2.0;
            let hit = c.hit_drag(x + 1.0, y, TILE.x - 2.0, TILE.y - 3.0, ("office-file", path)).on_hover_text(crate::tr!("{path}\n点击打开，拖出去可以复制", "{path}\nClick to open or drag to copy"; path = path.display()));
            let (hover, _) = c.hover_t(&hit);
            c.fill(x + 1.0, y, TILE.x - 2.0, TILE.y - 3.0, 9.0, Color32::from_white_alpha((hover * 18.0) as u8));
            self.file_icon_at(c, path, cx, y + 25.0, 34.0);
            let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
            c.centered_text(cx, y + 56.0, &c.fit(&name, 10.5, W::Regular, TILE.x - 6.0), 10.5, W::Regular, theme::WHITE, H::Center);
            let mut remove = false;
            hit.context_menu(|ui| {
                if ui.button(crate::tr!("打开", "Open")).clicked() { if path.exists() { cmds.push(Cmd::Open(path.clone())); } ui.close_menu(); }
                if ui.button(crate::tr!("在文件夹中显示", "Show in folder")).clicked() { cmds.push(Cmd::Reveal(path.clone())); ui.close_menu(); }
                if ui.button(crate::tr!("复制完整路径", "Copy full path")).clicked() { cmds.push(Cmd::Copy(path.display().to_string())); ui.close_menu(); }
                if ui.button(crate::tr!("从置物架移除", "Remove from shelf")).clicked() { remove = true; ui.close_menu(); }
                self.shelf_menu_rect = Some(egui::Frame::menu(ui.style()).widget_rect(ui.min_rect()));
            });
            let cross = c.hit(x + TILE.x - 19.0, y + 1.0, 17.0, 17.0, ("office-file-remove", path)).on_hover_text(crate::tr!("从置物架移除，保留原文件", "Remove from the shelf and keep the original file"));
            if hover > 0.02 || cross.hovered() {
                let badge = c.faded(if cross.hovered() { 1.0 } else { hover });
                badge.circle(x + TILE.x - 10.5, y + 9.5, 7.0, Color32::from_rgb(70, 50, 56));
                paint::close(&badge, x + TILE.x - 10.5, y + 9.5, 2.3, theme::WHITE);
            }
            if remove || cross.clicked() { self.shelf.remove(path); self.icons.remove(path); return; }
            if hit.drag_started() && path.exists() { cmds.push(Cmd::DragFiles(vec![path.clone()])); }
            else if hit.clicked() {
                if path.exists() { cmds.push(Cmd::Open(path.clone())); } else { self.say(crate::tr!("文件已移动或删除，可从置物架移除", "File moved or deleted. You can remove it from the shelf.")); }
            }
        }
    }

    fn draw_clips(&mut self, c: &Card, bottom: f32, cmds: &mut Vec<Cmd>) {
        if !self.settings.clipboard_history {
            self.office_empty(c, bottom - 24.0, crate::tr!("剪贴板记录已关闭", "Clipboard history is off"), crate::tr!("开启后，最近复制的文字会出现在这里", "Turn it on to see recently copied text"));
            let mid = (BODY_Y + bottom) / 2.0;
            if self.chip(c, (LEFT + RIGHT) / 2.0 - 32.0, mid + 12.0, 64.0, crate::tr!("开启", "Turn on"), "office-clip-enable", false).clicked() {
                self.settings.clipboard_history = true;
                self.clipboard.set_enabled(true);
                self.settings.save();
            }
            return;
        }
        let items = self.clipboard.lock().display_items();
        let visible = ((bottom - BODY_Y) / ROW) as usize;
        self.office_scrollbar(c, bottom, items.len(), visible);
        if items.is_empty() { return self.office_empty(c, bottom, crate::tr!("复制的文字会出现在这里", "Copied text appears here"), crate::tr!("记录保存在本机，重新打开仍可查看", "History is saved on this device")); }
        for (row, clip) in items.iter().skip(self.office.first).take(visible).enumerate() {
            let (y, key) = (BODY_Y + row as f32 * ROW, clip.text.as_str());
            let mid = y + ROW / 2.0;
            let id = egui::Id::new(key);
            let tip: String = key.chars().take(400).collect();
            let hit = self.row_hover(c, y, ROW, ("office-clip", id), 0);
            let hit = if c.live { hit.interact(egui::Sense::click_and_drag()) } else { hit };
            let hit = hit.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(crate::tr!("{tip}\n点击复制，也可拖到其他应用", "{tip}\nClick to copy or drag to another app"; tip = tip));
            let delete = c.hit(RIGHT - 17.0, y + 3.0, 18.0, 20.0, ("office-clip-delete", id)).on_hover_text(crate::tr!("删除这条记录", "Delete item"));
            let pin = c.hit(RIGHT - 38.0, y + 3.0, 19.0, 20.0, ("office-clip-pin", id)).on_hover_text(if clip.pinned { crate::tr!("取消固定", "Unpin") } else { crate::tr!("固定（清空时保留）", "Pin and keep when clearing") });
            paint::close(c, RIGHT - 8.0, mid, 2.4, if delete.hovered() { theme::WHITE } else { theme::GRAY });
            paint::pin(c, RIGHT - 28.0, mid, 9.0, if clip.pinned || pin.hovered() { theme::BLUE } else { theme::GRAY });
            self.text(c, RIGHT - 44.0, mid, &clip.at, 10.0, theme::DIM, H::Right);
            let right = RIGHT - 52.0 - c.text_w(&clip.at, 10.0, W::Regular);
            self.text(c, LEFT, mid, &c.fit(&crate::clipboard::preview(key), 12.0, W::Regular, right - LEFT), 12.0, theme::WHITE, H::Left);
            if delete.clicked() {
                let mut history = self.clipboard.lock();
                if let Some(index) = history.position(key) { history.remove(index); }
            } else if pin.clicked() {
                let mut history = self.clipboard.lock();
                let full = history.position(key).is_some_and(|index| !history.toggle_pin(index));
                drop(history);
                if full { self.say(crate::tr!("最多固定 {max} 条", "Up to {max} pinned items"; max = crate::clipboard::MAX_PINNED)); }
            } else if hit.drag_started_by(egui::PointerButton::Primary) { cmds.push(Cmd::DragText(key.to_owned())); }
            else if hit.clicked() { cmds.push(Cmd::Copy(key.to_owned())); self.say(crate::tr!("已复制", "Copied")); }
        }
    }

    fn office_results(&self, env: &Env, limit: usize) -> Vec<Found> {
        let query = self.office.query.trim();
        let mut found = Vec::new();
        let clips = |filter: &str| -> Vec<Found> {
            if !self.clipboard_active() { return Vec::new(); }
            self.clipboard.lock().items.iter().filter(|clip| clip.text.to_lowercase().contains(filter)).take(3)
                .map(|clip| Found { action: Action::Clip(clip.text.clone()), kind: crate::tr!("剪贴板", "Clipboard"), text: crate::clipboard::preview(&clip.text.chars().take(200).collect::<String>()), note: clip.at.clone() }).collect()
        };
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
        found.extend(clips(&needle));
        found.truncate(limit);
        found
    }

    fn draw_results(&mut self, c: &Card, env: &Env, bottom: f32, cmds: &mut Vec<Cmd>) {
        let results = self.office_results(env, ((bottom - BODY_Y) / ROW) as usize);
        self.office.selected = self.office.selected.min(results.len().saturating_sub(1));
        let mut run = (self.office.typing && c.live && c.ui.input(|input| input.key_pressed(egui::Key::Enter)) && !c.ui.ctx().viewport(|viewport| viewport.ime_owns_keys)).then_some(self.office.selected);
        if results.is_empty() { self.office_empty(c, bottom, crate::tr!("没有找到", "Nothing found"), crate::tr!("换个关键词试试，按 Esc 返回", "Try another keyword, or press Esc to go back")); }
        for (index, row) in results.iter().enumerate() {
            let y = BODY_Y + index as f32 * ROW;
            let mid = y + ROW / 2.0;
            let new = matches!(row.action, Action::New);
            let hit = self.row_hover(c, y, ROW, ("office-result", index), if index == self.office.selected { 28 } else { 0 }).on_hover_cursor(egui::CursorIcon::PointingHand);
            c.centered_text(LEFT + 2.0, mid, row.kind, 10.5, W::Semibold, if new { theme::LINK_SOFT } else { theme::GRAY }, H::Left);
            let note = c.fit(&row.note, 10.5, W::Regular, 120.0);
            let note = if new { crate::tr!("{note} · 回车添加", "{note} · Enter"; note = note) } else { note.to_string() };
            self.text(c, RIGHT - 2.0, mid, &note, 10.5, if new { theme::LINK_SOFT } else { theme::GRAY }, H::Right);
            let x = LEFT + 50.0;
            self.text(c, x, mid, &c.fit(&row.text, 12.0, W::Regular, RIGHT - 10.0 - c.text_w(&note, 10.5, W::Regular) - x), 12.0, theme::WHITE, H::Left);
            if hit.clicked() { run = Some(index); }
        }
        let Some(row) = run.and_then(|index| results.into_iter().nth(index)) else { return; };
        let draft_text = std::mem::take(&mut self.office.query);
        self.office_stop_typing();
        match row.action {
            Action::New => {
                let now = chrono::DateTime::from_timestamp(calendar_now(env), 0).map(|at| at.with_timezone(&chrono::Local).naive_local()).unwrap_or_default();
                let draft = input::parse(&draft_text, now);
                let mut item = TodoItem::new(&draft.title);
                item.due = draft.due.map(|due| due.format("%Y-%m-%d %H:%M").to_string());
                self.todos.items.insert(0, item);
                self.todos.save();
                self.todo_first = 0;
                self.say(crate::tr!("已添加：{note}", "Added: {note}"; note = row.note));
            }
            Action::Todo(index) => {
                self.office_tab(Tab::Tasks);
                self.office.first = self.todo_order(&env.today).iter().position(|&at| at == index).unwrap_or(0);
            }
            Action::Event(event) => {
                self.office_tab(Tab::Calendar);
                let (now, today) = (calendar_now(env), calendar_today(env));
                let mut seen = std::collections::HashSet::new();
                self.office.first = (0..14).flat_map(|shift| self.day_events(today + Duration::days(shift), now)).filter(|row| seen.insert((row.event.uid.clone(), row.event.start))).position(|row| row.event.uid == event.uid && row.event.start == event.start).unwrap_or(0);
            }
            Action::Mail(account, uid) => { self.show_page(MAIL_PAGE); self.mail.open_uid = Some((account, uid)); }
            Action::Clip(text) => { cmds.push(Cmd::Copy(text)); self.say(crate::tr!("已复制", "Copied")); }
        }
    }

    /// 输入框在面板画完后单独放置，和待办输入框一致。
    pub(crate) fn office_input(&mut self, ui: &mut egui::Ui, origin: egui::Pos2, cmds: &mut Vec<Cmd>) {
        if self.office.view.is_some() || self.calendar.draft.is_some() || self.task_dialog.is_some() { return; }
        if !ui.ctx().viewport(|viewport| viewport.ime_owns_keys) {
            let (up, down) = ui.input_mut(|input| (input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp), input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown)));
            if up { self.office.selected = self.office.selected.saturating_sub(1); }
            if down { self.office.selected += 1; }
        }
        let rect = Rect::from_min_size(origin + Vec2::new(LEFT + 10.0, INPUT_Y), Vec2::new(WIDTH - 40.0, INPUT_H));
        let before = self.office.query.clone();
        let edit = egui::TextEdit::singleline(&mut self.office.query).id(egui::Id::new("office-quick-input")).frame(false).margin(egui::Margin::ZERO)
            .vertical_align(egui::Align::Center).text_color(theme::WHITE).font(theme::font(12.5, W::Regular)).desired_width(rect.width())
            .hint_text(egui::RichText::new(crate::tr!("明天下午三点 交周报，或输入关键词搜索", "Submit report tomorrow 3pm, or search")).color(theme::DIM).font(theme::font(12.5, W::Regular)));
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

    /// 二级内容的第一行：返回和标题。
    fn office_heading(&mut self, c: &Card, title: &str) {
        let back = crate::tr!("‹ 返回", "‹ Back");
        let w = c.text_w(back, 11.0, W::Semibold) + 20.0;
        if self.chip(c, LEFT, INPUT_Y, w, back, "office-back", false).clicked() { self.office.view = None; }
        c.centered_text(LEFT + w + 10.0, INPUT_Y + 12.0, title, 13.0, W::Semibold, theme::WHITE, H::Left);
    }

    fn draw_wrap(&mut self, c: &Card, env: &Env, height: f32, cmds: &mut Vec<Cmd>) {
        self.office_heading(c, crate::tr!("下班收尾", "Wrap up"));
        let (done, held, open, next) = self.office_day(env);
        let half = (WIDTH - 10.0) / 2.0;
        for (index, (value, label)) in [(done.len(), crate::tr!("项待办完成", "tasks done")), (held.len(), crate::tr!("场会议结束", "meetings held"))].into_iter().enumerate() {
            let x = LEFT + index as f32 * (half + 10.0);
            c.fill(x, 68.0, half, 36.0, 9.0, theme::CARD);
            c.centered_text(x + 12.0, 86.0, &value.to_string(), 20.0, W::Semibold, theme::WHITE, H::Left);
            self.text(c, x + 20.0 + c.text_w(&value.to_string(), 20.0, W::Semibold), 87.0, label, 11.5, theme::GRAY, H::Left);
        }
        c.centered_text(LEFT, 118.0, if open.is_empty() { crate::tr!("今天的待办都做完了", "Everything for today is done") } else { crate::tr!("还没做完", "Still open") }, 11.0, W::Semibold, theme::GRAY, H::Left);
        let rows = ((height - 72.0 - 128.0) / 20.0) as usize;
        let shown = if open.len() > rows { rows - 1 } else { rows };
        for (index, text) in open.iter().take(shown).enumerate() {
            let y = 137.0 + index as f32 * 20.0;
            c.ring_centered(LEFT + 6.0, y, 4.5, 1.2, Color32::from_gray(120));
            self.text(c, LEFT + 19.0, y, &c.fit(text, 12.0, W::Regular, WIDTH - 19.0), 12.0, theme::WHITE, H::Left);
        }
        if open.len() > shown { self.text(c, LEFT + 19.0, 137.0 + shown as f32 * 20.0, &crate::tr!("另有 {n} 项", "{n} more"; n = open.len() - shown), 11.0, theme::GRAY, H::Left); }
        let tomorrow = next.map_or_else(|| crate::tr!("明天还没有安排", "Nothing scheduled tomorrow").to_owned(), |event| crate::tr!("明天第一场 {time} {title}", "First tomorrow: {time} {title}"; time = clock_text(event.start), title = event.title));
        self.text(c, LEFT, height - 60.0, &c.fit(&tomorrow, 11.5, W::Regular, WIDTH), 11.5, theme::GRAY, H::Left);
        let y = height - 46.0;
        let movable = { let mut copy = self.todos.items.clone(); postpone(&mut copy, calendar_today(env)) };
        let mut x = LEFT;
        for (label, id) in [(crate::tr!("复制日报", "Copy report"), "office-report"), (crate::tr!("到期的顺延到明天", "Move due tasks to tomorrow"), "office-postpone")] {
            if id == "office-postpone" && movable == 0 { continue; }
            let w = c.text_w(label, 11.0, W::Semibold) + 24.0;
            if self.chip(c, x, y, w, label, id, id == "office-report").clicked() {
                if id == "office-report" { cmds.push(Cmd::Copy(self.office_report(env))); self.say(crate::tr!("日报已复制", "Report copied")); }
                else {
                    let moved = postpone(&mut self.todos.items, calendar_today(env));
                    self.todos.save();
                    self.say(crate::tr!("已把 {moved} 项挪到明天", "Moved {moved} to tomorrow"; moved = moved));
                }
            }
            x += w + 8.0;
        }
    }

    fn draw_recap(&mut self, c: &Card, height: f32) {
        self.office_heading(c, crate::tr!("演示期间的消息", "While you presented"));
        let label = crate::tr!("都看过了", "Got it");
        let w = c.text_w(label, 11.0, W::Semibold) + 24.0;
        if self.chip(c, RIGHT - w, INPUT_Y, w, label, "office-seen", false).clicked() { self.office.missed.clear(); self.office.view = None; return; }
        let rows = ((height - 18.0 - 68.0) / 30.0) as usize;
        let shown = if self.office.missed.len() > rows { rows - 1 } else { rows };
        for (index, missed) in self.office.missed.iter().take(shown).enumerate() {
            let mid = 68.0 + index as f32 * 30.0 + 13.0;
            c.fill(LEFT, mid - 13.0, WIDTH, 26.0, 8.0, theme::CARD);
            let title = c.fit(&missed.title, 11.5, W::Semibold, 110.0);
            c.centered_text(LEFT + 10.0, mid, &title, 11.5, W::Semibold, theme::WHITE, H::Left);
            self.text(c, RIGHT - 10.0, mid, &missed.at, 10.5, theme::GRAY, H::Right);
            let x = LEFT + 20.0 + c.text_w(&title, 11.5, W::Semibold);
            self.text(c, x, mid, &c.fit(&missed.body, 11.5, W::Regular, RIGHT - 48.0 - x), 11.5, theme::GRAY, H::Left);
        }
        if self.office.missed.len() > shown { self.text(c, LEFT + 10.0, 68.0 + shown as f32 * 30.0 + 11.0, &crate::tr!("另有 {n} 条", "{n} more"; n = self.office.missed.len() - shown), 11.0, theme::GRAY, H::Left); }
    }
}
