//! 工作台的五个分栏。每个分栏都带上原功能页的全部操作，日程直接使用原页面。
use super::*;

/// 分区卡片的左右边界，两侧留给翻页箭头。
pub(super) const CARD_X: f32 = 36.0;
pub(super) const CARD_W: f32 = 347.0;
const GAP: f32 = 7.0;
/// 卡片标题行的高度。
const HEAD: f32 = 26.0;
pub(super) const LIST_Y: f32 = BODY_Y + HEAD;
const COLUMNS: usize = 5;
const TILE_W: f32 = WIDTH / COLUMNS as f32;
const WARN: Color32 = Color32::from_rgb(255, 122, 110);
const MESSAGE: Color32 = Color32::from_rgb(199, 168, 255);

impl Tab {
    /// 每类内容一个颜色，分栏、卡片标题和图标用同一个。
    pub(super) fn accent(self) -> Color32 {
        match self {
            Self::Today => Color32::from_rgb(255, 196, 92), Self::Tasks => Color32::from_rgb(104, 211, 145), Self::Calendar => theme::LINK_SOFT,
            Self::Shelf => Color32::from_rgb(255, 156, 96), Self::Clips => Color32::from_rgb(184, 156, 255),
        }
    }

    pub(super) fn icon(self, c: &Card, x: f32, y: f32, color: Color32) {
        match self {
            Self::Today => paint::page_shortcut_icon(c, crate::app::WEATHER_PAGE, x, y, color),
            Self::Tasks => paint::page_shortcut_icon(c, TODO_PAGE, x, y, color),
            Self::Calendar => paint::page_shortcut_icon(c, CALENDAR_PAGE, x, y, color),
            Self::Shelf => paint::page_shortcut_icon(c, SHELF_PAGE, x, y, color),
            Self::Clips => {
                c.stroke(x - 4.6, y - 4.4, 9.2, 10.0, 2.0, 1.15, color);
                c.fill(x - 2.4, y - 5.8, 4.8, 2.8, 1.2, color);
            }
        }
    }
}

impl App {
    pub(super) fn office_card(&self, c: &Card, x: f32, y: f32, w: f32, h: f32) {
        if self.glassy() { paint::glass_chip(c, x, y, w, h, 12.0, 0.05); return; }
        // 玻璃皮肤下卡片也透一点，背后的光和雪还看得见。
        c.fill(x, y, w, h, 12.0, if self.effective_skin().is_lens() { Color32::from_black_alpha(84) } else { theme::CARD });
        c.stroke(x, y, w, h, 12.0, 0.8, Color32::from_white_alpha(16));
    }

    /// 卡片标题：图标、名称和数量。返回标题右端的位置。
    fn office_head(&self, c: &Card, tab: Tab, x: f32, y: f32, title: &str, count: &str) -> f32 {
        tab.icon(c, x + 6.0, y + 13.0, tab.accent());
        c.centered_text(x + 18.0, y + 13.5, title, 12.0, W::Semibold, theme::WHITE, H::Left);
        let end = x + 24.0 + c.text_w(title, 12.0, W::Semibold);
        self.text(c, end, y + 14.0, count, 10.5, theme::GRAY, H::Left);
        end + c.text_w(count, 10.5, W::Regular)
    }

    /// 标题行右侧的小按钮，从右往左排。
    fn office_head_button(&self, c: &Card, right: &mut f32, y: f32, label: &str, tip: &str, id: &str, warn: bool) -> bool {
        let w = c.text_w(label, 10.5, W::Semibold) + 16.0;
        *right -= w;
        let (base, hover) = if warn { (Color32::from_rgb(120, 28, 36), Color32::from_rgb(150, 34, 44)) } else { (theme::BTN, theme::BTN_HOVER) };
        let (hit, inner) = paint::capsule(c, *right, y + 4.0, w, 18.0, id, base, hover);
        inner.centered_text(*right + w / 2.0, y + 13.0, label, 10.5, W::Semibold, theme::WHITE, H::Center);
        *right -= 5.0;
        hit.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip).clicked()
    }

    /// 点标题进入对应分栏。
    fn office_more(&mut self, c: &Card, tab: Tab, x: f32, y: f32, w: f32) {
        let hit = c.hit(x, y, w, HEAD - 2.0, ("office-more", tab)).on_hover_cursor(egui::CursorIcon::PointingHand);
        let (hover, _) = c.hover_t(&hit);
        self.text(c, x + w - 10.0, y + 13.5, "›", 13.0, paint::mix(theme::DIM, theme::WHITE, hover), H::Right);
        if hit.clicked() { self.office_tab(tab); }
    }

    // ================= 今天 =================
    pub(super) fn draw_today(&mut self, c: &Card, env: &Env, bottom: f32, cmds: &mut Vec<Cmd>) {
        let calendar = self.module_on(CALENDAR_PAGE);
        let events = if calendar { self.day_events(calendar_today(env), calendar_now(env)) } else { Vec::new() };
        // 有具体时间的排在全天安排前面。
        let lead = events.iter().position(|row| !row.event.all_day).unwrap_or(0);
        self.draw_lead(c, env, events.get(lead), calendar, cmds);
        let y = BODY_Y + 60.0 + GAP;
        let h = bottom - y;

        let left = 203.0;
        self.office_card(c, CARD_X, y, left, h);
        let todos = self.open_todos(&env.today);
        self.office_head(c, Tab::Tasks, LEFT, y, crate::tr!("待办", "Tasks"), &if todos.is_empty() { String::new() } else { todos.len().to_string() });
        self.office_more(c, Tab::Tasks, CARD_X, y, left);
        let rows = ((h - HEAD - 3.0) / 25.0) as usize;
        if todos.is_empty() {
            let text = if self.module_on(TODO_PAGE) { crate::tr!("今天的都做完了", "All done for today") } else { crate::tr!("待办页面已关闭", "Tasks are off") };
            self.text(c, CARD_X + left / 2.0, y + HEAD + (h - HEAD) / 2.0 - 4.0, text, 11.5, theme::GRAY, H::Center);
        }
        for (row, &index) in todos.iter().take(rows).enumerate() {
            if self.todo_row(c, env, Rect::from_min_size(egui::pos2(LEFT, y + HEAD + row as f32 * 25.0), Vec2::new(left - 20.0, 25.0)), index, false, cmds) { return; }
        }

        let (x, w) = (CARD_X + left + GAP, CARD_W - left - GAP);
        let half = (h - GAP) / 2.0;
        let rows = ((half - HEAD + 2.0) / 18.0) as usize;
        self.office_card(c, x, y, w, half);
        self.office_head(c, Tab::Calendar, x + 10.0, y, crate::tr!("稍后", "Later"), "");
        self.office_more(c, Tab::Calendar, x, y, w);
        let later: Vec<_> = events.iter().enumerate().filter(|(index, _)| *index != lead).map(|(_, row)| row).collect();
        if later.is_empty() { self.text(c, x + 10.0, y + HEAD + 7.0, crate::tr!("没有更多安排", "Nothing else"), 11.0, theme::GRAY, H::Left); }
        for (index, row) in later.iter().take(rows).enumerate() {
            let time = if row.event.all_day { crate::tr!("全天", "All day").to_owned() } else { clock_text(row.event.start) };
            if self.short_row(c, x, y + HEAD + index as f32 * 18.0 - 2.0, w, &time, &row.event.title, ("office-later", index)) {
                self.office_event(&row.event);
                return;
            }
        }
        self.draw_messages(c, x, y + half + GAP, w, half, rows, cmds);
    }

    /// 单行摘要：左边是时间或来源，右边是内容。
    fn short_row(&self, c: &Card, x: f32, y: f32, w: f32, lead: &str, text: &str, id: impl std::hash::Hash) -> bool {
        let hit = c.hit(x + 4.0, y, w - 8.0, 18.0, id).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(text);
        let (hover, _) = c.hover_t(&hit);
        c.fill(x + 4.0, y, w - 8.0, 18.0, 6.0, Color32::from_white_alpha((hover * 18.0) as u8));
        let lead = c.fit(lead, 10.5, W::Semibold, 48.0);
        c.centered_text(x + 10.0, y + 9.0, &lead, 10.5, W::Semibold, theme::GRAY, H::Left);
        let left = x + 16.0 + c.text_w(&lead, 10.5, W::Semibold);
        self.text(c, left, y + 9.0, &c.fit(text, 11.0, W::Regular, x + w - 10.0 - left), 11.0, theme::WHITE, H::Left);
        hit.clicked()
    }

    /// 最要紧的一件事：正在开的会，或接下来的安排。
    fn draw_lead(&mut self, c: &Card, env: &Env, row: Option<&EventRow>, calendar: bool, cmds: &mut Vec<Cmd>) {
        let (y, h, accent) = (BODY_Y, 60.0, Tab::Calendar.accent());
        self.office_card(c, CARD_X, y, CARD_W, h);
        let Some(row) = row else {
            Tab::Calendar.icon(c, LEFT + 8.0, y + 30.0, accent);
            c.centered_text(LEFT + 26.0, y + 30.0, if calendar { crate::tr!("今天没有其他安排了", "Nothing else today") } else { crate::tr!("日程页面已关闭", "Calendar is off") }, 13.0, W::Semibold, theme::WHITE, H::Left);
            let mut right = RIGHT;
            if calendar && self.office_head_button(c, &mut right, y + 17.0, crate::tr!("＋ 日程", "＋ Event"), crate::tr!("新建日程", "New event"), "office-new-event", false) { self.open_calendar_editor(None); }
            return;
        };
        let (now, event) = (calendar_now(env), &row.event);
        let running = !event.all_day && event.start <= now;
        let soon = running || !event.all_day && event.start - now <= 900;
        c.fill(CARD_X, y, CARD_W, h, 12.0, paint::alpha(accent, if running { 0.20 } else if soon { 0.14 } else { 0.07 }));
        let hit = c.hit(CARD_X, y, CARD_W, h, "office-lead").on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(&event.title);
        let state = if event.all_day { crate::tr!("全天", "All day").to_owned() }
            else if running { event.end.map_or_else(|| crate::tr!("进行中", "Now").to_owned(), |end| crate::tr!("进行中 · 还剩 {n} 分钟", "Now · {n} min left"; n = (end - now + 59) / 60)) }
            else if event.start - now < 3600 { crate::tr!("接下来 · {n} 分钟后", "Next · in {n} min"; n = (event.start - now + 59) / 60) }
            else { crate::tr!("接下来", "Next").to_owned() };
        c.centered_text(LEFT, y + 16.0, &state, 11.0, W::Semibold, if soon { accent } else { theme::GRAY }, H::Left);
        if !event.all_day {
            let span = event.end.map_or_else(|| clock_text(event.start), |end| format!("{} – {}", clock_text(event.start), clock_text(end)));
            c.centered_text(RIGHT, y + 16.0, &span, 11.5, W::Semibold, theme::WHITE, H::Right);
        }
        let mut right = RIGHT;
        if let Some((link, label)) = row.join.as_deref().filter(|_| soon).and_then(|link| Some((link, crate::meeting_link::service(link)?.join_label()))) {
            let w = c.text_w(&label, 11.5, W::Semibold) + 24.0;
            right -= w;
            let (button, inner) = paint::capsule(c, right, y + 27.0, w, 24.0, "office-join", JOIN_BLUE, JOIN_BLUE_HOVER);
            inner.centered_text(right + w / 2.0, y + 39.0, &label, 11.5, W::Semibold, theme::WHITE, H::Center);
            right -= 10.0;
            if button.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { cmds.push(Cmd::OpenUrl(link.to_owned())); return; }
        }
        c.centered_text(LEFT, y + 38.0, &c.fit(&event.title, 16.0, W::Semibold, right - LEFT), 16.0, W::Semibold, theme::WHITE, H::Left);
        if let Some(end) = event.end.filter(|end| running && *end > event.start) {
            let share = ((now - event.start) as f32 / (end - event.start) as f32).clamp(0.0, 1.0);
            c.fill(LEFT, y + h - 5.5, WIDTH, 2.0, 1.0, Color32::from_white_alpha(28));
            c.fill(LEFT, y + h - 5.5, WIDTH * share, 2.0, 1.0, accent);
        }
        if hit.clicked() { let event = event.clone(); self.office_event(&event); }
    }

    /// 在日程分栏里选中这一条。
    pub(super) fn office_event(&mut self, event: &Meeting) {
        self.office_tab(Tab::Calendar);
        self.calendar.agenda = false;
        self.open_calendar_at(event);
    }

    fn draw_messages(&mut self, c: &Card, x: f32, y: f32, w: f32, h: f32, rows: usize, cmds: &mut Vec<Cmd>) {
        self.office_card(c, x, y, w, h);
        paint::page_shortcut_icon(c, MAIL_PAGE, x + 16.0, y + 13.0, MESSAGE);
        c.centered_text(x + 28.0, y + 13.5, crate::tr!("消息", "Messages"), 12.0, W::Semibold, theme::WHITE, H::Left);
        let held = self.office.missed.len();
        let note = |text: &str| self.text(c, x + 10.0, y + HEAD + 7.0, &c.fit(text, 11.0, W::Regular, w - 20.0), 11.0, theme::GRAY, H::Left);
        if self.office_protecting() {
            return note(&if held == 0 { crate::tr!("保护中，消息先收着", "Holding messages").to_owned() } else { crate::tr!("保护中，已收着 {held} 条", "Holding {held} messages"; held = held) });
        }
        let mut row = 0;
        if held > 0 {
            if self.short_row(c, x, y + HEAD - 2.0, w, crate::tr!("演示期间", "Held"), &crate::tr!("{held} 条 ›", "{held} ›"; held = held), "office-missed") { self.office.view = Some(View::Recap); return; }
            row += 1;
        }
        let chats: Vec<_> = self.pending_messengers.iter().take(rows - row).cloned().collect();
        for unread in chats {
            if self.short_row(c, x, y + HEAD - 2.0 + row as f32 * 18.0, w, unread.source.name(), crate::tr!("有新消息", "New messages"), ("office-chat", row)) { cmds.push(Cmd::ViewMessenger(unread)); return; }
            row += 1;
        }
        let mails: Vec<_> = if self.mail_active() { self.mail.recent.iter().take(rows - row).map(|mail| (mail.from.clone(), mail.subject.clone(), mail.account.clone(), mail.uid)).collect() } else { Vec::new() };
        for (from, subject, account, uid) in mails {
            if self.short_row(c, x, y + HEAD - 2.0 + row as f32 * 18.0, w, &from, &subject, ("office-mail", row)) { self.show_page(MAIL_PAGE); self.mail.open_uid = Some((account, uid)); return; }
            row += 1;
        }
        if row == 0 { note(crate::tr!("没有新消息", "No new messages")); }
    }

    // ================= 待办 =================
    /// 画一条待办，列表有增删或打开了编辑时返回 `true`。`full` 时直接显示提醒和删除按钮。
    fn todo_row(&mut self, c: &Card, env: &Env, area: Rect, index: usize, full: bool, cmds: &mut Vec<Cmd>) -> bool {
        let (x, y, h, mid) = (area.left(), area.top(), area.height(), area.center().y);
        let item = self.todos.items[index].clone();
        let (done, today) = (item.done_for(&env.today), item.scheduled_on(&env.today));
        let ink = if today { c.clone() } else { c.faded(0.5) };
        let row = c.hit(x - 5.0, y, area.width() + 10.0, h, ("office-todo", index));
        let (hover, _) = c.hover_t(&row);
        c.fill(x - 5.0, y + 1.0, area.width() + 10.0, h - 2.0, 7.0, Color32::from_white_alpha((hover * 16.0) as u8));
        let repeat = if item.is_repeating() { format!("\n{}{}", crate::model::repeat_label(item.repeat), if today { "" } else { crate::tr!(" · 今天不用做", " · Not due today") }) } else { String::new() };
        let row = row.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(crate::tr!("{text}{repeat}\n点击修改，右键更多", "{text}{repeat}\nClick to edit, right-click for more"; text = item.text, repeat = repeat));
        let check = c.hit(x - 5.0, y, 25.0, h, ("office-check", index)).on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(if done { crate::tr!("取消完成", "Mark incomplete") } else { crate::tr!("标为完成", "Mark done") });
        let (hover, _) = c.hover_t(&check);
        let green = Tab::Tasks.accent();
        if done { c.circle(x + 7.0, mid, 6.0, green); paint::check(c, x + 7.0, mid, 6.0, 1.0, 1.4, Color32::BLACK); }
        else {
            ink.ring_centered(x + 7.0, mid, 6.0, 1.3, paint::mix(Color32::from_gray(120), green, hover));
            if hover > 0.02 && today { paint::check(&c.faded(hover * 0.8), x + 7.0, mid, 6.0, 1.0, 1.4, green); }
        }
        let mut right = area.right();
        let (mut delete, mut remind) = (false, false);
        if full {
            let cross = c.hit(right - 15.0, y + 3.0, 18.0, h - 6.0, ("office-todo-delete", index)).on_hover_text(crate::tr!("删除待办", "Delete task"));
            paint::close(c, right - 6.0, mid, 2.4, if cross.hovered() { theme::WHITE } else { theme::GRAY });
            delete = cross.clicked();
            let clock = c.hit(right - 35.0, y + 3.0, 19.0, h - 6.0, ("office-todo-reminder", index)).on_hover_text(item.reminder_text().map_or_else(
                || crate::tr!("设置提醒与每周重复", "Set a reminder and weekly repeat").to_owned(), |due| crate::tr!("提醒：{due} · 点击修改", "Reminder: {due} · Click to edit"; due = due)));
            let tone = if item.due.is_some() || clock.hovered() { theme::LINK_SOFT } else { theme::GRAY };
            c.ring(right - 25.5, mid, 4.7, 1.1, tone);
            c.path(&[(right - 25.5, mid - 2.5), (right - 25.5, mid), (right - 23.2, mid + 1.0)], 1.1, tone);
            remind = clock.clicked();
            right -= 41.0;
        }
        if let Some(due) = item.due.as_deref() {
            let stamp = format!("{} {}", env.today, env.clock.get(..5).unwrap_or(""));
            let (text, late) = if item.is_repeating() { (format!("{} {}", crate::model::repeat_label(item.repeat), due.get(11..16).unwrap_or("")), false) } else { (due_text(due, &env.today), !done && due < stamp.as_str()) };
            self.text(&ink, right, mid, &text, 10.5, if late { WARN } else { theme::GRAY }, H::Right);
            right -= c.text_w(&text, 10.5, W::Regular) + 8.0;
        }
        self.text(&ink, x + 21.0, mid, &c.fit(&item.text, 12.0, W::Regular, right - x - 21.0), 12.0, if done { theme::DIM } else { theme::WHITE }, H::Left);

        let (mut edit, mut swap) = (row.clicked(), None);
        row.context_menu(|ui| {
            if let Some(path) = &item.source_image {
                if ui.button(crate::tr!("定位原图", "Locate image")).clicked() { cmds.push(Cmd::Reveal(path.clone())); ui.close_menu(); }
            }
            if ui.button(crate::tr!("编辑与提醒…", "Edit task and reminder…")).clicked() { edit = true; ui.close_menu(); }
            if item.due.is_some() && ui.button(crate::tr!("取消提醒", "Remove reminder")).clicked() { self.todos.items[index].due = None; self.todos.save(); ui.close_menu(); }
            if !self.settings.todo_sort_by_due {
                let order = self.todo_order(&env.today);
                let at = order.iter().position(|&i| i == index);
                for (step, label) in [(-1_isize, crate::tr!("上移", "Move up")), (1, crate::tr!("下移", "Move down"))] {
                    let Some(&other) = at.and_then(|at| order.get(at.checked_add_signed(step)?)) else { continue; };
                    let next = &self.todos.items[other];
                    if next.done_for(&env.today) != done || next.scheduled_on(&env.today) != today { continue; }
                    if ui.button(label).clicked() { swap = Some(other); ui.close_menu(); }
                }
            }
            if ui.button(crate::tr!("删除", "Delete")).clicked() { delete = true; ui.close_menu(); }
            self.shelf_menu_rect = Some(egui::Frame::menu(ui.style()).widget_rect(ui.min_rect()));
        });
        if let Some(other) = swap {
            self.todos.items.swap(index, other);
            if self.todos.try_save().is_err() { self.todos.items.swap(index, other); self.say(crate::tr!("排序保存失败，请重试", "Could not save task order. Try again.")); }
            return true;
        }
        if delete { self.todos.items.remove(index); self.todos.save(); return true; }
        if remind { self.open_task_reminder(index); return true; }
        if check.clicked() {
            if !today { self.say(crate::tr!("{repeat}的待办，今天不用做", "Not due today ({repeat})"; repeat = crate::model::repeat_label(item.repeat))); return false; }
            self.todos.items[index].toggle(&env.today);
            self.todos.save();
            if !done { self.pet.react(crate::extras::PetState::Happy); }
            self.say(if done { crate::tr!("已恢复", "Restored") } else { crate::tr!("已完成", "Done") });
            return true;
        }
        if edit { self.open_task_dialog(index); }
        edit
    }

    pub(super) fn draw_tasks(&mut self, c: &Card, env: &Env, bottom: f32, cmds: &mut Vec<Cmd>) {
        self.office_card(c, CARD_X, BODY_Y, CARD_W, bottom - BODY_Y);
        let (done, total) = self.todos.progress(&env.today);
        let end = self.office_head(c, Tab::Tasks, LEFT, BODY_Y, crate::tr!("待办", "Tasks"), &crate::tr!("今天完成 {done}/{total}", "{done}/{total} done today"; done = done, total = total));
        if total > 0 {
            c.fill(end + 8.0, BODY_Y + 12.5, 44.0, 3.0, 1.5, Color32::from_white_alpha(36));
            c.fill(end + 8.0, BODY_Y + 12.5, 44.0 * done as f32 / total as f32, 3.0, 1.5, Tab::Tasks.accent());
        }
        let mut right = RIGHT;
        if self.office_head_button(c, &mut right, BODY_Y, crate::tr!("＋ 新建", "＋ New"), crate::tr!("在下方输入，可以带上时间", "Type below. Times are understood."), "office-new-task", false) { self.office_start_typing(); return; }
        let by_time = self.settings.todo_sort_by_due;
        let label = if by_time { crate::tr!("按提醒时间", "By due time") } else { crate::tr!("原始顺序", "Original order") };
        if self.office_head_button(c, &mut right, BODY_Y, label, crate::tr!("切换待办排序，已完成的仍在最后", "Change the task order. Completed tasks stay last."), "office-todo-sort", false) {
            self.settings.todo_sort_by_due = !by_time;
            self.settings.save();
            self.office.first = 0;
        }
        // 未完成在前，已完成沉底。CalDAV 待办只读，接在最后。
        let order = self.todo_order(&env.today);
        let synced: Vec<_> = self.synced_tasks().map(|task| (task.title.clone(), task.due.as_ref().map(|due| due.to_string()))).collect();
        let (total, visible) = (order.len() + synced.len(), ((bottom - LIST_Y - 3.0) / ROW) as usize);
        self.office_scrollbar(c, bottom, total, visible);
        if total == 0 { return self.office_empty(c, bottom, crate::tr!("还没有待办", "No tasks yet"), crate::tr!("在下面写一句，比如「明天下午三点 交周报」", "Type one below, such as \"Submit report tomorrow 3pm\"")); }
        for row in 0..visible.min(total) {
            let (index, y) = (self.office.first + row, LIST_Y + row as f32 * ROW);
            if let Some(&item) = order.get(index) {
                if self.todo_row(c, env, Rect::from_min_size(egui::pos2(LEFT, y), Vec2::new(WIDTH, ROW)), item, true, cmds) { return; }
                continue;
            }
            let (title, due) = &synced[index - order.len()];
            let due = due.as_ref().map(|date| crate::tr!("\n截止：{date}", "\nDue: {date}"; date = date)).unwrap_or_default();
            c.hit(LEFT, y, WIDTH, ROW, ("office-synced", index)).on_hover_text(crate::tr!("{title}\nCalDAV · 只读{due}", "{title}\nCalDAV · Read only{due}"; title = title, due = due));
            c.circle(LEFT + 7.0, y + ROW / 2.0, 2.4, Color32::from_gray(110));
            self.text(c, LEFT + 21.0, y + ROW / 2.0, &c.fit(title, 12.0, W::Regular, WIDTH - 90.0), 12.0, theme::WHITE, H::Left);
            self.text(c, RIGHT, y + ROW / 2.0, crate::tr!("同步 · 只读", "Synced"), 10.0, theme::DIM, H::Right);
        }
    }

    // ================= 日程 =================
    fn office_calendar_rows(&self) -> usize { if self.settings.office_size == Size::Full { 2 } else { 0 } }

    /// 直接使用原来的日程页面：月历、列表、同步、入会和编辑都在。
    pub(super) fn draw_events(&mut self, c: &Card, env: &Env, bottom: f32) {
        // 本月已经取过或正在取时，这里直接返回。
        if c.live { self.request_calendar_month(false); }
        self.office_card(c, CARD_X - 5.0, BODY_Y, CARD_W + 5.0, bottom - BODY_Y);
        self.page_calendar(&c.shifted(CALENDAR_SHIFT.x, CALENDAR_SHIFT.y), &c.shifted(CALENDAR_SHIFT.x, BODY_Y - 4.0), env, self.office_calendar_rows());
    }

    pub(super) fn office_calendar_scroll(&mut self, cursor: egui::Pos2, env: &Env) -> Option<(&mut usize, usize)> {
        self.calendar_scroll(cursor - CALENDAR_SHIFT, env, self.office_calendar_rows())
    }

    // ================= 置物架 =================
    /// 置物架的文件列表正显示在当前页面上。
    pub(crate) fn shelf_files_shown(&self) -> bool {
        self.shelf_tab == 0 && (self.page == SHELF_PAGE || self.page == OFFICE_PAGE && self.office.view.is_none() && self.office.tab == Tab::Shelf && self.office.query.trim().is_empty())
    }

    /// 摘要、识别、翻译等结果占用整块正文，返回后回到列表。
    fn office_smart(&mut self, c: &Card, tab: Tab, bottom: f32, cmds: &mut Vec<Cmd>) -> bool {
        self.shelf_tab = usize::from(tab == Tab::Clips);
        #[cfg(windows)]
        if !matches!(self.smart_shelf, crate::shelf_smart::SmartShelf::Idle) {
            self.office_card(c, CARD_X, BODY_Y, CARD_W, bottom - BODY_Y);
            let title = if tab == Tab::Clips { crate::tr!("文字处理", "Text tools") } else { crate::tr!("文件识别", "Read file") };
            self.office_head(c, tab, LEFT, BODY_Y, title, "");
            return self.smart_shelf_page(&c.shifted(0.0, self.office_drop_shift()), cmds);
        }
        let _ = (c, bottom, cmds);
        false
    }

    /// 原置物架的整块面板（拖入提示、处理结果）在正文里居中时的下移距离。
    pub(crate) fn office_drop_shift(&self) -> f32 {
        let bottom = self.office_bar_y() - 7.0;
        LIST_Y - 31.0 + (bottom - LIST_Y - 93.0) / 2.0 - 4.0
    }

    pub(super) fn draw_shelf(&mut self, c: &Card, env: &Env, bottom: f32, cmds: &mut Vec<Cmd>) {
        let drag = self.drag_a;
        if drag <= 0.002 && self.office_smart(c, Tab::Shelf, bottom, cmds) { return; }
        self.office_card(c, CARD_X, BODY_Y, CARD_W, bottom - BODY_Y);
        let n = self.shelf.items.len();
        self.office_head(c, Tab::Shelf, LEFT, BODY_Y, crate::tr!("置物架", "Shelf"), &if n == 0 { String::new() } else { crate::tr!("{n} 个文件", "{n} files"; n = n) });
        let mut right = RIGHT;
        if self.office_head_button(c, &mut right, BODY_Y, crate::tr!("＋ 添加", "＋ Add"), crate::tr!("从电脑选择文件", "Choose files from your computer"), "office-new-file", false) { cmds.push(Cmd::AddFiles); }
        if n > 0 {
            let confirming = self.confirm_clear.is_some();
            let tip = if confirming { crate::tr!("再点一次清空置物架（文件本身不动）", "Click again to clear the shelf and keep the files") } else { crate::tr!("清空置物架", "Clear the shelf") };
            if self.office_head_button(c, &mut right, BODY_Y, if confirming { crate::tr!("确认", "Confirm") } else { crate::tr!("清空", "Clear") }, tip, "office-shelf-clear", confirming) {
                if confirming {
                    self.shelf.clear();
                    self.icons.clear();
                    self.shelf_born.clear();
                    self.shelf_x.clear();
                    self.shelf_first = 0;
                    self.confirm_clear = None;
                    self.say(crate::tr!("置物架已清空（文件本身没动）", "Shelf cleared. Files kept."));
                } else { self.confirm_clear = Some(self.t); }
                return;
            }
        }
        if n == 0 {
            c.dashed(LEFT, LIST_Y + 2.0, WIDTH, bottom - LIST_Y - 12.0, 12.0, 1.2, Color32::from_gray(70), 0.0);
            let mid = (LIST_Y + bottom) / 2.0 - 4.0;
            paint::tray(c, (LEFT + RIGHT) / 2.0, mid - 26.0, 28.0, 0.0, Color32::from_gray(200), Color32::from_gray(80));
            self.office_empty(c, bottom + 16.0, crate::tr!("把文件拖到这儿", "Drop files here"), crate::tr!("只记位置，不复制文件 · 点一下打开", "Stores file paths · Click to open"));
        } else {
            let floor = bottom - 27.0;
            let rows = ((floor - LIST_Y) / 69.0) as usize;
            let tile = Vec2::new(TILE_W, ((floor - LIST_Y) / rows as f32).min(82.0));
            self.office_scrollbar(c, floor + 3.0, n.div_ceil(COLUMNS), rows);
            #[cfg(windows)]
            {
                let before = self.shelf_tools.selection.is_some();
                self.shelf_tools_bar(&c.shifted(LEFT - 42.0, bottom - 23.0 - 109.0));
                // 进入选择时先勾上眼前能看到的文件。
                if !before && self.shelf_tools.selection.is_some() {
                    self.shelf_tools.selection = Some(self.shelf.items.iter().skip(self.office.first * COLUMNS).take(rows * COLUMNS).cloned().collect());
                }
            }
            self.shelf_grid(&c.faded(1.0 - 0.86 * drag), env, tile, rows, cmds);
        }
        if drag > 0.002 { self.drag_overlay(&c.faded(drag).shifted(0.0, self.office_drop_shift())); }
    }

    /// 拖动手柄排序：返回正在移动的文件、落点和手上卡片的中心。
    fn shelf_grid_drag(&mut self, c: &Card, env: &Env, tile: Vec2, rows: usize) -> Option<(usize, usize, egui::Pos2)> {
        let n = self.shelf.items.len();
        let drag = self.shelf_reorder.as_mut()?;
        let (pointer, released) = c.ui.input(|i| {
            for event in &i.events {
                if let egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, .. } = event { return (Some(*pos), true); }
            }
            if env.primary_down == Some(false) { (env.cursor, true) } else { (i.pointer.interact_pos(), false) }
        });
        if released { c.ui.ctx().stop_dragging(); }
        let bottom = LIST_Y + rows as f32 * tile.y;
        let Some(p) = pointer.map(|p| c.to_local(p)).filter(|p| drag.from < n && (0.0..=crate::app::PW).contains(&p.x) && (0.0..=bottom + 80.0).contains(&p.y)) else {
            if released { self.shelf_reorder = None; }
            return None;
        };
        let cell = Vec2::new(((p.x - LEFT) / tile.x).clamp(0.0, COLUMNS as f32 - 0.01), ((p.y - LIST_Y) / tile.y).clamp(0.0, rows as f32 - 0.01));
        let to = ((self.office.first + cell.y as usize) * COLUMNS + cell.x as usize).min(n - 1);
        drag.to = to;
        if released {
            let from = drag.from;
            self.shelf_reorder = None;
            if from != to {
                let path = self.shelf.items.remove(from);
                self.shelf.items.insert(to, path);
                self.shelf.save();
            }
            return None;
        }
        // 拖到上下边缘时翻一行，排在后面的位置也够得着。
        let edge = if p.y < LIST_Y { -1 } else if p.y > bottom { 1 } else { 0 };
        if edge != drag.edge { drag.edge = edge; drag.step_at = self.t + 0.35; }
        if edge != 0 {
            if self.t >= drag.step_at {
                self.office.first = self.office.first.saturating_add_signed(edge as isize).min(self.office.scroll_max);
                drag.step_at = self.t + 0.3;
            }
            c.ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64((drag.step_at - self.t).max(0.0)));
        }
        c.ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        Some((drag.from, to, egui::pos2(p.x - drag.grab_x, p.y + tile.y / 2.0 - 10.0)))
    }

    fn shelf_grid(&mut self, c: &Card, env: &Env, tile: Vec2, rows: usize, cmds: &mut Vec<Cmd>) {
        let held = if c.live { self.shelf_grid_drag(c, env, tile, rows) } else { None };
        let n = self.shelf.items.len();
        let (start, end) = (self.office.first * COLUMNS, ((self.office.first + rows) * COLUMNS).min(n));
        self.icons.retain(&self.shelf.items[start.saturating_sub(COLUMNS)..(end + COLUMNS).min(n)]);
        let from = held.map(|(from, ..)| from);
        #[cfg(windows)]
        let selecting = self.shelf_tools.selection.is_some();
        #[cfg(not(windows))]
        let selecting = false;
        let grid = c.clipped(LEFT - 4.0, LIST_Y - 2.0, WIDTH + 8.0, rows as f32 * tile.y + 4.0);
        let cell = |slot: usize| egui::pos2(LEFT + (slot % COLUMNS) as f32 * tile.x, LIST_Y + (slot / COLUMNS) as f32 * tile.y);
        if let Some((_, to, _)) = held {
            let at = cell(to) - Vec2::new(0.0, self.office.first as f32 * tile.y);
            grid.dashed(at.x + 2.0, at.y + 1.0, tile.x - 4.0, tile.y - 4.0, 9.0, 1.0, theme::LINK_SOFT, 0.0);
        }
        // 正在移动的最后画，压在其他文件上面。
        let order: Vec<usize> = (start.saturating_sub(COLUMNS)..(end + COLUMNS).min(n)).filter(|i| Some(*i) != from).chain(from).collect();
        for i in order {
            let Some(path) = self.shelf.items.get(i).cloned() else { continue; };
            let slot = match held {
                Some((from, to, _)) if from < i && i <= to => i - 1,
                Some((from, to, _)) if to <= i && i < from => i + 1,
                _ => i,
            };
            let lifted = Some(i) == from;
            let ctx = c.ui.ctx();
            let slide = |axis: &str, value: f32| ctx.animate_value_with_time(egui::Id::new(("office-tile", axis, &path)), value, 0.14);
            let at = egui::pos2(slide("x", cell(slot).x), slide("y", cell(slot).y) - self.office.first as f32 * tile.y);
            let at = if lifted { held.map_or(at, |(.., p)| p - tile / 2.0) } else { at };
            if at.y > LIST_Y + rows as f32 * tile.y - 6.0 || at.y < LIST_Y - tile.y + 6.0 { continue; }
            if self.shelf_tile(if lifted { c } else { &grid }, i, &path, at, tile, lifted, selecting, cmds) { return; }
        }
    }

    /// 一个文件。点击打开，拖出复制，左上角手柄排序，右键有全部操作。移除后返回 `true`。
    #[allow(clippy::too_many_arguments)]
    fn shelf_tile(&mut self, c: &Card, index: usize, path: &std::path::PathBuf, at: egui::Pos2, tile: Vec2, lifted: bool, selecting: bool, cmds: &mut Vec<Cmd>) -> bool {
        let (x, y, w, h, cx) = (at.x + 2.0, at.y + 1.0, tile.x - 4.0, tile.y - 4.0, at.x + tile.x / 2.0);
        let hit = c.hit_drag(x, y, w, h, ("office-file", path));
        let quiet = self.shelf_reorder.is_some();
        let grip = (self.shelf.items.len() > 1 && !selecting && (!quiet || lifted)).then(|| c.hit_drag(x, y, 17.0, 20.0, ("office-file-grip", path)));
        let on_grip = grip.as_ref().is_some_and(|grip| grip.hovered() || grip.is_pointer_button_down_on());
        let (hover, press) = c.hover_t(&hit);
        let over = !quiet && c.live && c.ui.input(|i| i.pointer.hover_pos()).is_some_and(|p| Rect::from_min_size(egui::pos2(x, y), Vec2::new(w, h)).contains(c.to_local(p)));
        let hint = !quiet && !on_grip && self.shelf_menu_rect.is_none() && !hit.context_menu_opened() && !hit.secondary_clicked();
        #[allow(unused_mut)]
        let mut picked = false;
        #[cfg(windows)]
        if let Some(selected) = &self.shelf_tools.selection { picked = selected.contains(path); }
        if lifted {
            c.fill(x, y, w, h, 9.0, Color32::from_rgb(31, 48, 67));
            c.stroke(x, y, w, h, 9.0, 1.0, theme::LINK_SOFT);
        } else if picked {
            c.fill(x, y, w, h, 9.0, paint::alpha(theme::LINK_SOFT, 0.16));
            c.stroke(x, y, w, h, 9.0, 1.0, theme::LINK_SOFT);
        } else { c.fill(x, y, w, h, 9.0, Color32::from_white_alpha(9 + (hover.max(f32::from(u8::from(over))) * 14.0) as u8)); }
        // 刚放进来的文件亮一下，找得到落在哪里。
        if let Some(age) = self.shelf_born.get(path).map(|at| (self.t - at) as f32).filter(|age| *age < 0.8) {
            c.faded(1.0 - age / 0.8).stroke(x, y, w, h, 9.0, 1.4, theme::CYAN);
            c.ui.ctx().request_repaint();
        }
        let inner = c.scaled(cx, y + h / 2.0, 1.0 - 0.04 * press);
        self.file_icon_at(&inner, path, cx, y + h * 0.33, 30.0);
        let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        inner.centered_text(cx, y + h - 20.0, &c.fit(&name, 10.5, W::Regular, w - 6.0), 10.5, W::Regular, theme::WHITE, H::Center);
        let meta = self.icons.get(c.ui.ctx(), path).map(|preview| preview.metadata).unwrap_or_default();
        self.text(&inner, cx, y + h - 8.0, &c.fit(&meta, 9.0, W::Regular, w - 6.0), 9.0, theme::GRAY, H::Center);
        #[cfg(windows)]
        if let Some(selected) = &mut self.shelf_tools.selection {
            if hit.clicked() && !selected.remove(path) { selected.insert(path.clone()); }
            if picked {
                c.circle(x + w - 10.0, y + 10.0, 6.5, theme::LINK);
                paint::check(c, x + w - 10.0, y + 10.0, 6.5, 1.0, 1.3, Color32::WHITE);
            } else { c.ring(x + w - 10.0, y + 10.0, 6.0, 1.2, theme::GRAY); }
            if picked && hit.drag_started() {
                let paths: Vec<_> = self.shelf.items.iter().filter(|path| selected.contains(*path)).cloned().collect();
                if paths.iter().any(|path| !path.exists()) { self.say(crate::tr!("部分文件已移动或删除，请重新选择", "Some files were moved or deleted. Select again.")); }
                else { cmds.push(Cmd::DragFiles(paths)); }
            } else if hint {
                let count = selected.len();
                hit.on_hover_text(if picked { crate::tr!("{path}\n拖动可一起复制所选的 {count} 项", "{path}\nDrag to copy all {count} selected items"; path = path.display(), count = count) } else { path.display().to_string() });
            }
            return false;
        }
        if let Some(grip) = grip {
            // 按下就记住起点，快速拖放也接得住。
            if grip.is_pointer_button_down_on() && c.ui.input(|i| i.pointer.primary_pressed()) {
                let grab_x = c.ui.input(|i| i.pointer.press_origin()).map_or(0.0, |p| c.to_local(p).x - cx);
                self.shelf_reorder = Some(crate::pages::ShelfReorder { from: index, to: index, first: self.shelf_first, grab_x, edge: 0, step_at: 0.0 });
                self.confirm_clear = None;
                c.ui.ctx().request_repaint();
            }
            if over || on_grip || lifted {
                let ink = if on_grip || lifted { theme::WHITE } else { theme::GRAY };
                for dx in [6.0, 10.0] { for dy in [6.0, 10.0, 14.0] { c.circle(x + dx, y + dy, 1.2, ink); } }
            }
            if !quiet { grip.on_hover_cursor(egui::CursorIcon::Grab).on_hover_text(crate::tr!("拖动调整顺序", "Drag to reorder")); }
        }
        if quiet { return false; }
        let cross = c.hit(x + w - 19.0, y, 19.0, 19.0, ("office-file-remove", path));
        if over {
            c.circle(x + w - 9.5, y + 9.5, 7.0, if cross.hovered() { Color32::from_rgb(96, 52, 60) } else { Color32::from_rgb(62, 48, 53) });
            paint::close(c, x + w - 9.5, y + 9.5, 2.3, theme::WHITE);
        }
        let mut remove = cross.clicked();
        if hint { cross.on_hover_text(crate::tr!("从置物架移除，保留原文件", "Remove from the shelf and keep the original file")); }
        hit.context_menu(|ui| {
            if ui.button(crate::tr!("打开", "Open")).clicked() { if path.exists() { cmds.push(Cmd::Open(path.clone())); } ui.close_menu(); }
            if ui.button(crate::tr!("在文件夹中显示", "Show in folder")).clicked() { cmds.push(Cmd::Reveal(path.clone())); ui.close_menu(); }
            if ui.button(crate::tr!("复制完整路径", "Copy full path")).clicked() { cmds.push(Cmd::Copy(path.display().to_string())); ui.close_menu(); }
            #[cfg(windows)]
            if let Some(label) = crate::shelf_tools::smart_label(path) {
                if ui.button(label).clicked() { self.smart_shelf_file(path.clone(), c.ui.ctx()); ui.close_menu(); }
            }
            if ui.button(crate::tr!("从置物架移除", "Remove from shelf")).clicked() { remove = true; ui.close_menu(); }
            self.shelf_menu_rect = Some(egui::Frame::menu(ui.style()).widget_rect(ui.min_rect()));
        });
        if remove {
            self.shelf.remove(path);
            self.icons.remove(path);
            self.shelf_born.remove(path);
            return true;
        }
        if hit.drag_started() && path.exists() { cmds.push(Cmd::DragFiles(vec![path.clone()])); }
        else if hit.clicked() {
            if path.exists() { cmds.push(Cmd::Open(path.clone())); } else { self.say(crate::tr!("文件已移动或删除，可从置物架移除", "File moved or deleted. You can remove it from the shelf.")); }
        }
        if hint { hit.on_hover_text(crate::tr!("{path}\n点击打开，拖出去可以复制，右键更多", "{path}\nClick to open, drag to copy, right-click for more"; path = path.display())); }
        false
    }

    // ================= 剪贴板 =================
    pub(super) fn draw_clips(&mut self, c: &Card, bottom: f32, cmds: &mut Vec<Cmd>) {
        if self.office_smart(c, Tab::Clips, bottom, cmds) { return; }
        self.office_card(c, CARD_X, BODY_Y, CARD_W, bottom - BODY_Y);
        let title = crate::tr!("剪贴板", "Clipboard");
        if !self.settings.clipboard_history {
            self.office_head(c, Tab::Clips, LEFT, BODY_Y, title, "");
            self.office_empty(c, bottom - 26.0, crate::tr!("剪贴板记录已关闭", "Clipboard history is off"), crate::tr!("开启后，最近复制的文字会出现在这里", "Turn it on to see recently copied text"));
            let mid = (LIST_Y + bottom) / 2.0;
            if self.chip(c, (LEFT + RIGHT) / 2.0 - 32.0, mid + 12.0, 64.0, crate::tr!("开启", "Turn on"), "office-clip-enable", false).clicked() {
                self.settings.clipboard_history = true;
                self.clipboard.set_enabled(true);
                self.settings.save();
            }
            return;
        }
        let items = self.clipboard.lock().display_items();
        self.office_head(c, Tab::Clips, LEFT, BODY_Y, title, &if items.is_empty() { String::new() } else { crate::tr!("{n} 条", "{n} items"; n = items.len()) });
        if items.iter().any(|clip| !clip.pinned) {
            let confirming = self.clip_confirm_clear.is_some_and(|at| self.t - at < 3.0);
            if !confirming { self.clip_confirm_clear = None; }
            let tip = if confirming { crate::tr!("再点一次清空未固定的记录", "Click again to clear unpinned items") } else { crate::tr!("清空未固定的记录", "Clear unpinned items") };
            let mut right = RIGHT;
            if self.office_head_button(c, &mut right, BODY_Y, if confirming { crate::tr!("确认", "Confirm") } else { crate::tr!("清空", "Clear") }, tip, "office-clip-clear", confirming) {
                if confirming {
                    self.clipboard.lock().clear_recent();
                    self.office.first = 0;
                    self.clip_confirm_clear = None;
                    self.say(crate::tr!("剪贴板记录已清空（固定的保留）", "Clipboard history cleared. Pinned items kept."));
                } else { self.clip_confirm_clear = Some(self.t); }
                return;
            }
        }
        let visible = ((bottom - LIST_Y - 3.0) / ROW) as usize;
        self.office_scrollbar(c, bottom, items.len(), visible);
        if items.is_empty() { return self.office_empty(c, bottom, crate::tr!("复制的文字会出现在这里", "Copied text appears here"), crate::tr!("记录保存在本机，重新打开仍可查看", "History is saved on this device")); }
        for (row, clip) in items.iter().skip(self.office.first).take(visible).enumerate() {
            let (y, key) = (LIST_Y + row as f32 * ROW, clip.text.as_str());
            let (mid, id) = (y + ROW / 2.0, egui::Id::new(key));
            let tip: String = key.chars().take(400).collect();
            let hit = self.row_hover(c, y, ROW, ("office-clip", id), 0);
            let hit = if c.live { hit.interact(egui::Sense::click_and_drag()) } else { hit };
            let hit = hit.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(crate::tr!("{tip}\n点击复制，也可拖到其他应用", "{tip}\nClick to copy or drag to another app"; tip = tip));
            let button = |right: f32, w: f32, name: &str, hint: &str| c.hit(RIGHT - right, y + 3.0, w, ROW - 6.0, (name, id)).on_hover_text(hint).on_hover_cursor(egui::CursorIcon::PointingHand);
            let delete = button(16.0, 19.0, "office-clip-delete", crate::tr!("删除这条记录", "Delete item"));
            let pin = button(37.0, 20.0, "office-clip-pin", if clip.pinned { crate::tr!("取消固定", "Unpin") } else { crate::tr!("固定（清空时保留）", "Pin and keep when clearing") });
            let topped = clip.top_order.is_some();
            let top = button(58.0, 20.0, "office-clip-top", if topped { crate::tr!("取消置顶", "Remove from top") } else { crate::tr!("置顶显示", "Move to top") });
            let tone = |on: bool| if on { theme::LINK_SOFT } else { theme::GRAY };
            paint::close(c, RIGHT - 6.5, mid, 2.4, if delete.hovered() { theme::WHITE } else { theme::GRAY });
            paint::pin(c, RIGHT - 27.0, mid, 9.0, tone(clip.pinned || pin.hovered()));
            let (x, ink) = (RIGHT - 48.0, tone(topped || top.hovered()));
            c.seg((x - 4.5, mid - 5.0), (x + 4.5, mid - 5.0), 1.2, ink);
            c.path(&[(x - 3.2, mid + 1.0), (x, mid - 2.0), (x + 3.2, mid + 1.0)], 1.2, ink);
            c.seg((x, mid - 2.0), (x, mid + 4.8), 1.2, ink);
            let mut right = RIGHT - 63.0;
            #[cfg(windows)]
            {
                let smart = button(95.0, 33.0, "office-clip-smart", crate::tr!("提取待办、翻译或润色", "Create task, translate or polish"));
                c.centered_text(RIGHT - 78.5, mid, crate::tr!("处理", "Tools"), 10.5, W::Semibold, if smart.hovered() { theme::WHITE } else { theme::LINK_SOFT }, H::Center);
                if smart.clicked() { self.smart_shelf_text(key.to_owned(), c.ui.ctx()); return; }
                right -= 35.0;
            }
            self.text(c, right, mid, &clip.at, 10.0, theme::DIM, H::Right);
            right -= c.text_w(&clip.at, 10.0, W::Regular) + 8.0;
            self.text(c, LEFT, mid, &c.fit(&crate::clipboard::preview(key), 12.0, W::Regular, right - LEFT), 12.0, theme::WHITE, H::Left);
            if delete.clicked() {
                let mut history = self.clipboard.lock();
                if let Some(index) = history.position(key) { history.remove(index); }
            } else if pin.clicked() {
                let mut history = self.clipboard.lock();
                let full = history.position(key).is_some_and(|index| !history.toggle_pin(index));
                drop(history);
                if full { self.say(crate::tr!("最多固定 {max} 条", "Up to {max} pinned items"; max = crate::clipboard::MAX_PINNED)); }
            } else if top.clicked() {
                if self.clipboard.lock().toggle_top(key) == Some(true) { self.office.first = 0; }
                c.ui.ctx().request_repaint();
            } else if hit.drag_started_by(egui::PointerButton::Primary) { cmds.push(Cmd::DragText(key.to_owned())); }
            else if hit.clicked() { self.office_copy_clip(key, cmds); }
        }
    }

    /// 从记录里复制，保留原来的格式和排序。
    pub(super) fn office_copy_clip(&mut self, text: &str, cmds: &mut Vec<Cmd>) {
        #[cfg(all(windows, not(test)))]
        {
            let _ = &cmds;
            self.say(if crate::clipboard::copy_history(text) { crate::tr!("已复制", "Copied") } else { crate::tr!("复制失败，请重试", "Couldn't copy. Try again.") });
        }
        #[cfg(any(not(windows), test))]
        cmds.push(Cmd::Copy(text.to_owned()));
    }
}
