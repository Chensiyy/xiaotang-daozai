//! 工作台：把日程、待办、文件、剪贴板和消息放在一个功能页里，另有快捷输入、演示保护和下班收尾。
//! 页面没有开启时，这里的提醒、快捷键和保护都不工作。
pub mod call;
pub(crate) mod input;
mod tabs;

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
const LEFT: f32 = 46.0;
const RIGHT: f32 = 373.0;
const WIDTH: f32 = RIGHT - LEFT;
/// 收尾和消息清单的标题行。
const HEAD_Y: f32 = 36.0;
const TABS_Y: f32 = 34.0;
const TABS_H: f32 = 26.0;
const BODY_Y: f32 = 67.0;
const BAR_H: f32 = 26.0;
const ROW: f32 = 26.0;
/// 原日程页面放进正文时移动的距离。
const CALENDAR_SHIFT: Vec2 = Vec2::new(3.0, 60.0);

/// 工作台页面的高度。宽度和其他页面一致，切页时岛体不会左右跳。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Size { #[default] Standard, Full }

impl Size {
    pub const ALL: [Self; 2] = [Self::Standard, Self::Full];
    pub fn key(self) -> &'static str { match self { Self::Standard => "standard", Self::Full => "full" } }
    pub fn parse(key: &str) -> Self { Self::ALL.into_iter().find(|size| size.key() == key).unwrap_or_default() }
    pub(crate) fn height(self) -> f32 { match self { Self::Standard => 320.0, Self::Full => 358.0 } }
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

struct EventRow { event: Meeting, join: Option<String> }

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
    /// 输入框右端，随旁边按钮的文字宽度变化。
    pub input_right: f32,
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
        if tab == Tab::Calendar { self.request_calendar_month(false); }
    }

    /// 页面已并入工作台时，改为打开工作台里对应的分栏。
    pub(crate) fn office_route(&mut self, page: usize) -> usize {
        if !self.settings.merged_into_office(page) { return page; }
        self.office_tab(match page { TODO_PAGE => Tab::Tasks, CALENDAR_PAGE => Tab::Calendar, _ if self.shelf_tab == 1 => Tab::Clips, _ => Tab::Shelf });
        OFFICE_PAGE
    }

    /// 拖着文件进来时切到置物架分栏。
    pub(crate) fn office_catch_files(&mut self) {
        self.office_stop_typing();
        self.office_tab(Tab::Shelf);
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
    pub(crate) fn office_scroll(&mut self, cursor: egui::Pos2, env: &Env) -> Option<(&mut usize, usize)> {
        let plain = self.office.view.is_none() && self.office.query.trim().is_empty();
        if plain && self.office.tab == Tab::Calendar { return self.office_calendar_scroll(cursor, env); }
        // 结果面板占着正文时没有列表可滚。
        #[cfg(windows)]
        if plain && matches!(self.office.tab, Tab::Shelf | Tab::Clips) && !matches!(self.smart_shelf, crate::shelf_smart::SmartShelf::Idle) { return None; }
        let body = Rect::from_min_max(egui::pos2(tabs::CARD_X, BODY_Y), egui::pos2(tabs::CARD_X + tabs::CARD_W, self.office_bar_y() - 7.0));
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
        let searching = !self.office.query.trim().is_empty();
        self.office_tab_row(c, env, &tabs, searching);
        self.office_bar(c, self.office_bar_y());
        if self.office.view.is_some() { return; }
        let bottom = self.office_bar_y() - 7.0;
        if self.office.tab == Tab::Today { self.office.first = 0; }
        self.office.scroll_max = 0;
        if searching { return self.draw_results(c, env, bottom, cmds); }
        match self.office.tab {
            Tab::Today => self.draw_today(c, env, bottom, cmds),
            Tab::Tasks => self.draw_tasks(c, env, bottom, cmds),
            Tab::Calendar => self.draw_events(c, env, bottom),
            Tab::Shelf => self.draw_shelf(c, env, bottom, cmds),
            Tab::Clips => self.draw_clips(c, bottom, cmds),
        }
    }

    fn office_track(&self) -> Color32 { if self.glassy() || self.effective_skin().is_lens() { Color32::from_white_alpha(18) } else { theme::TRACK } }

    fn office_bar_y(&self) -> f32 { self.settings.office_size.height() - 18.0 - BAR_H }

    /// 顶部分栏：等宽排开，各带图标和颜色，选中的一格亮起。
    fn office_tab_row(&mut self, c: &Card, env: &Env, tabs: &[(Tab, &'static str)], searching: bool) {
        let (y, h) = (TABS_Y, TABS_H);
        c.fill(tabs::CARD_X, y, tabs::CARD_W, h, h / 2.0, self.office_track());
        let w = (tabs::CARD_W - 4.0) / tabs.len() as f32;
        let mut chosen = None;
        for (index, &(tab, label)) in tabs.iter().enumerate() {
            let x = tabs::CARD_X + 2.0 + index as f32 * w;
            let on = self.office.tab == tab && !searching;
            let hit = c.hit(x, y, w, h, ("office-tab", tab)).on_hover_cursor(egui::CursorIcon::PointingHand);
            let (hover, _) = c.hover_t(&hit);
            c.fill(x, y + 2.0, w, h - 4.0, h / 2.0 - 2.0, if on { paint::alpha(tab.accent(), 0.24) } else { Color32::from_white_alpha((hover * 18.0) as u8) });
            // 今天还剩几项，跟在分栏名后面。
            let count = match tab { Tab::Tasks => self.open_todos(&env.today).len(), Tab::Calendar => self.day_events(calendar_today(env), calendar_now(env)).len(), _ => 0 };
            let count = if count == 0 { String::new() } else { count.min(99).to_string() };
            let name = c.text_w(label, 11.5, W::Semibold);
            let extra = if count.is_empty() { 0.0 } else { c.text_w(&count, 10.0, W::Semibold) + 3.0 };
            let left = x + (w - name - extra - 16.0) / 2.0;
            tab.icon(&c.scaled(left + 6.0, y + h / 2.0, 0.9), left + 6.0, y + h / 2.0, if on { tab.accent() } else { paint::mix(theme::GRAY, tab.accent(), hover) });
            c.centered_text(left + 16.0, y + h / 2.0, label, 11.5, W::Semibold, if on { theme::WHITE } else { paint::mix(theme::GRAY, theme::WHITE, hover) }, H::Left);
            c.centered_text(left + 19.0 + name, y + h / 2.0 + 0.5, &count, 10.0, W::Semibold, tab.accent(), H::Left);
            if hit.clicked() { chosen = Some(tab); }
        }
        if let Some(tab) = chosen { self.office_stop_typing(); self.office_tab(tab); }
    }

    /// 底部操作条：输入框，加上收尾和保护两个动作。
    fn office_bar(&mut self, c: &Card, y: f32) {
        let mid = y + BAR_H / 2.0;
        let protecting = self.office_protecting();
        let mut right = tabs::CARD_X + tabs::CARD_W;
        for (label, tip, id) in [
            (crate::tr!("收尾", "Wrap up"), crate::tr!("整理今天、顺延待办、生成日报", "Review the day and write a report"), "office-wrap"),
            (if protecting { crate::tr!("保护中", "Guarded") } else { crate::tr!("保护", "Guard") }, crate::tr!("截图和共享屏幕里隐藏岛仔，并暂存消息", "Hide Daozai from screen sharing and hold messages"), "office-guard"),
        ] {
            let w = c.text_w(label, 11.0, W::Semibold) + 20.0;
            right -= w;
            if self.chip(c, right, y + 1.0, w, label, id, id == "office-guard" && protecting).on_hover_text(tip).clicked() {
                self.office_stop_typing();
                if id == "office-wrap" { self.office.view = Some(View::Wrap); return; }
                self.office_toggle_protection();
            }
            right -= 6.0;
        }
        let (x, w) = (tabs::CARD_X, right - tabs::CARD_X);
        self.office.input_right = right;
        c.fill(x, y, w, BAR_H, BAR_H / 2.0, self.office_track());
        if self.office.typing {
            c.stroke(x, y, w, BAR_H, BAR_H / 2.0, 1.0, paint::alpha(theme::BLUE, 0.65));
            // 清空并回到原来的分栏。
            let close = c.hit(right - 27.0, y, 27.0, BAR_H, "office-clear").on_hover_text(crate::tr!("清空并返回（Esc）", "Clear and go back (Esc)")).on_hover_cursor(egui::CursorIcon::PointingHand);
            let (hover, _) = c.hover_t(&close);
            c.circle(right - 14.0, mid, 7.5, Color32::from_white_alpha(26 + (hover * 30.0) as u8));
            paint::close(c, right - 14.0, mid, 2.5, theme::WHITE);
            if close.clicked() { self.office_stop_typing(); }
        } else {
            let field = c.hit(x, y, w, BAR_H, "office-add").on_hover_cursor(egui::CursorIcon::Text);
            let (hover, _) = c.hover_t(&field);
            c.fill(x, y, w, BAR_H, BAR_H / 2.0, Color32::from_white_alpha((hover * 16.0) as u8));
            paint::plus(c, x + 14.0, mid, 5.0, theme::LINK_SOFT, Color32::BLACK);
            self.text(c, x + 26.0, mid, &c.fit(crate::tr!("记一条待办，或搜索全部内容", "Add a task, or search everything"), 11.5, W::Regular, w - 38.0), 11.5, theme::GRAY, H::Left);
            if field.clicked() { self.office_start_typing(); }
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
        let track = bottom - tabs::LIST_Y - 8.0;
        let thumb = (track * visible as f32 / total as f32).max(14.0);
        let y = tabs::LIST_Y + 2.0 + (track - thumb) * self.office.first as f32 / self.office.scroll_max as f32;
        c.fill(RIGHT + 5.5, tabs::LIST_Y + 2.0, 2.5, track, 1.25, Color32::from_white_alpha(14));
        c.fill(RIGHT + 5.5, y, 2.5, thumb, 1.25, Color32::from_white_alpha(70));
    }

    fn office_empty(&self, c: &Card, bottom: f32, title: &str, hint: &str) {
        let mid = (tabs::LIST_Y + bottom) / 2.0 - 4.0;
        c.centered_text((LEFT + RIGHT) / 2.0, mid - 9.0, title, 12.5, W::Semibold, theme::WHITE, H::Center);
        self.text(c, (LEFT + RIGHT) / 2.0, mid + 10.0, &c.fit(hint, 11.0, W::Regular, WIDTH), 11.0, theme::GRAY, H::Center);
    }

    fn day_events(&self, day: NaiveDate, now: i64) -> Vec<EventRow> {
        let mut events: Vec<_> = self.calendar_entries(day).into_iter().filter(|entry| !has_ended(entry.event, now))
            .map(|entry| EventRow { event: entry.event.clone(), join: entry.join.map(str::to_owned) }).collect();
        events.sort_by_key(|row| (!row.event.all_day, row.event.start));
        events
    }

    fn open_todos(&self, today: &str) -> Vec<usize> {
        if !self.module_on(TODO_PAGE) { return Vec::new(); }
        self.todo_order(today).into_iter().filter(|&i| { let item = &self.todos.items[i]; item.scheduled_on(today) && !item.done_for(today) }).collect()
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
        self.office_card(c, tabs::CARD_X, BODY_Y, tabs::CARD_W, bottom - BODY_Y);
        self.text(c, LEFT, BODY_Y + 14.0, crate::tr!("回车确认，上下键选择", "Enter to confirm, arrows to choose"), 10.5, theme::DIM, H::Left);
        let results = self.office_results(env, ((bottom - tabs::LIST_Y - 3.0) / ROW) as usize);
        self.office.selected = self.office.selected.min(results.len().saturating_sub(1));
        let mut run = (self.office.typing && c.live && c.ui.input(|input| input.key_pressed(egui::Key::Enter)) && !c.ui.ctx().viewport(|viewport| viewport.ime_owns_keys)).then_some(self.office.selected);
        if results.is_empty() { self.office_empty(c, bottom, crate::tr!("没有找到", "Nothing found"), crate::tr!("换个关键词试试，按 Esc 返回", "Try another keyword, or press Esc to go back")); }
        for (index, row) in results.iter().enumerate() {
            let y = tabs::LIST_Y + index as f32 * ROW;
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
            Action::Event(event) => self.office_event(&event),
            Action::Mail(account, uid) => { self.show_page(MAIL_PAGE); self.mail.open_uid = Some((account, uid)); }
            Action::Clip(text) => self.office_copy_clip(&text, cmds),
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
        let rect = Rect::from_min_size(origin + Vec2::new(tabs::CARD_X + 14.0, self.office_bar_y()), Vec2::new(self.office.input_right - tabs::CARD_X - 44.0, BAR_H));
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
        if self.chip(c, LEFT, HEAD_Y, w, back, "office-back", false).clicked() { self.office.view = None; }
        c.centered_text(LEFT + w + 10.0, HEAD_Y + 12.0, title, 13.0, W::Semibold, theme::WHITE, H::Left);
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
        if self.chip(c, RIGHT - w, HEAD_Y, w, label, "office-seen", false).clicked() { self.office.missed.clear(); self.office.view = None; return; }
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
