use super::*;
use crate::app::{Cmd, PW, TODO_PAGE};
use crate::model::{Dock, IslandShape, Skin, TodoItem};
use crate::office::{Size, View};

const TODAY: &str = "2026-10-28";

fn at(day: &str, clock: &str) -> i64 {
    chrono::NaiveDateTime::parse_from_str(&format!("{day} {clock}"), "%Y-%m-%d %H:%M").unwrap().and_local_timezone(chrono::Local).unwrap().timestamp()
}
fn event(title: &str, day: &str, from: &str, to: &str, join: Option<&str>) -> crate::local_calendar::Entry {
    crate::local_calendar::Entry { reminder: None, event: crate::mail::Meeting { uid: title.into(), title: title.into(), at: format!("{} {from}", &day[5..]), start: at(day, from), end: Some(at(day, to)), all_day: false, join: join.map(str::to_owned) } }
}
fn todo(text: &str, due: Option<&str>) -> TodoItem { TodoItem { text: text.into(), due: due.map(str::to_owned), ..Default::default() } }

fn office() -> H {
    let mut h = H::new();
    h.app.settings.pet = false;
    h.app.settings.office_mode = true;
    h.app.settings.office_auto_protect = false;
    h.app.settings.office_wrap = false;
    h.app.todos.items = vec![todo("交三季度预算表", Some("2026-10-28 11:30")), todo("回复陈珂的合同修改", Some("2026-10-27 17:00")), todo("预订周五会议室", None), todo("整理用户访谈记录", Some("2026-10-28 16:00")), todo("更新产品路线图", None), todo("报销差旅", None)];
    h.app.todos.items.push(TodoItem { done_on: Some(TODAY.into()), ..todo("核对供应商报价", None) });
    h.app.calendar.local = vec![
        event("早间站会", TODAY, "09:00", "09:15", None),
        event("产品方案评审", TODAY, "09:30", "10:15", Some("https://meeting.tencent.com/dm/AbC123")),
        event("排期对齐", TODAY, "10:20", "11:00", Some("https://zoom.us/j/123456789")),
        event("客户走访准备", TODAY, "14:00", "15:00", None),
        event("周报整理", TODAY, "17:00", "17:30", None),
        event("和设计确认图标", "2026-10-29", "10:00", "10:30", None),
    ];
    h.frame(vec![]);
    h
}
fn settle(h: &mut H) { for _ in 0..90 { h.frame(vec![]); } }
fn open(h: &mut H) { h.app.office_open_default(); h.app.expand_page(); h.app.hold_open = true; settle(h); assert_eq!(h.app.office_view(), Some(View::Work)); }
fn shown(h: &H, text: &str) -> bool { h.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text().contains(text))) }
fn key(key: egui::Key) -> egui::Event { egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() } }

/// 设置 `DAOZAI_OFFICE_PREVIEW_DIR` 时保存画面，供人工核对排版。
fn shot(h: &mut H, name: &str, clock: &str) {
    let Some(dest) = std::env::var_os("DAOZAI_OFFICE_PREVIEW_DIR") else { return; };
    let dest = std::path::PathBuf::from(dest);
    std::fs::create_dir_all(&dest).unwrap();
    let side = h.app.settings.dock.is_side();
    let (w, height) = if side { (crate::side_dock::SIDE_W, crate::side_dock::SIDE_H) } else { (crate::app::CANVAS_W, WIN_H) };
    let win = Rect::from_min_size(Pos2::ZERO, Vec2::new(if side { w } else { WIN_W }, height));
    let mut raster = feature_raster_sized(w, height);
    for frame in 0..55 {
        h.t += 1.0 / 60.0;
        let env = Env { t: h.t, clock: format!("{clock}:00"), today: TODAY.into(), date: "10月28日 周三".into(), cursor: h.cursor, ..Default::default() };
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(w, height))), time: Some(h.t), focused: true,
            viewports: std::iter::once((egui::ViewportId::ROOT, egui::ViewportInfo { native_pixels_per_point: Some(2.0), ..Default::default() })).collect(), ..Default::default() };
        let output = h.ctx.run(raw, |ctx| { egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| { h.app.frame(ui, win, &env); }); });
        raster.update_textures(&output.textures_delta);
        if frame < 54 { raster.free_textures(&output.textures_delta); continue; }
        raster.buf.fill([0.55, 0.62, 0.70, 1.0]);
        raster.draw(&h.ctx.tessellate(output.shapes, output.pixels_per_point), output.pixels_per_point);
        raster.free_textures(&output.textures_delta);
    }
    let mut rgba = Vec::new();
    raster.to_rgba8(&mut rgba);
    let image = image::RgbaImage::from_raw((w * 2.0) as u32, (height * 2.0) as u32, rgba).unwrap();
    let (x, y, cw, ch) = if side { (0, (height as u32).saturating_sub(400), (w * 2.0) as u32, 800) } else { (0, 0, 1280, 720) };
    image::imageops::crop_imm(&image, x, y, cw, ch).to_image().save(dest.join(format!("{name}.png"))).unwrap();
}

#[test]
fn office_mode_off_keeps_the_regular_pages() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = office();
    h.app.settings.office_mode = false;
    h.office_hotkey_pressed = true;
    h.app.office_open_default();
    h.app.expand_page();
    h.app.hold_open = true;
    settle(&mut h);
    assert_eq!((h.app.office_view(), h.app.panel_w(), h.app.w.target), (None, PW, PW));
    assert!(!h.app.is_editing() && !h.app.office_protecting());
    assert!(!crate::model::Settings::default().office_mode, "默认保持关闭");
}

#[test]
fn workbench_sizes_fit_every_dock() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for dock in Dock::ALL {
        for size in Size::ALL {
            let mut h = office();
            h.app.settings.dock = dock;
            h.app.settings.office_size = size;
            open(&mut h);
            let panel = h.app.office_size().unwrap();
            assert!((h.app.w.pos - panel.x).abs() < 1.0 && (h.app.h.pos - panel.y).abs() < 1.0, "{dock:?} {size:?}：{} × {}", h.app.w.pos, h.app.h.pos);
            let limit = if dock.is_side() { crate::side_dock::SIDE_W } else { WIN_W };
            assert!(panel.x + crate::app::FLARE * 2.0 < limit && panel.y < WIN_H - 20.0);
            for text in ["产品方案评审", if size == Size::Full && !dock.is_side() { "加入腾讯会议" } else { "加入" }, "交三季度预算", "页面"] { assert!(shown(&h, text), "{dock:?} {size:?} 缺少 {text}"); }
            assert!(!shown(&h, "早间站会"), "已经结束的不占位置");
            if dock == Dock::Top { shot(&mut h, &format!("work-{}", size.key()), "09:41"); }
            else if size == Size::Full { shot(&mut h, &format!("work-{dock:?}"), "09:41"); }
            // 收起后不再占用办公尺寸。
            h.app.hold_open = false;
            h.app.hover_lock = true;
            h.cursor = Some(Pos2::new(5.0, WIN_H - 5.0));
            for _ in 0..240 { h.frame(vec![]); }
            assert_eq!((h.app.open, h.app.office_view()), (false, None), "{dock:?} {size:?}");
        }
    }
}

#[test]
fn workbench_controls_do_what_they_say() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = office();
    open(&mut h);
    h.click_text("加入");
    assert!(h.cmds.iter().chain(&h.app.pending).any(|cmd| matches!(cmd, Cmd::OpenUrl(url) if url.contains("meeting.tencent.com"))));
    assert_eq!(h.app.office_view(), Some(View::Work), "点加入不离开工作台");
    let before = h.app.todos.items.iter().filter(|item| item.done_on.is_some()).count();
    h.click_text("回复陈珂的合同修改");
    assert_eq!(h.app.todos.items.iter().filter(|item| item.done_on.is_some()).count(), before + 1);
    h.click_text("大");
    settle(&mut h);
    assert_eq!(h.app.settings.office_size, Size::Full);
    assert!((h.app.w.pos - 560.0).abs() < 1.0);
    let page = h.app.page;
    h.wheel(-40.0);
    assert_eq!((h.app.office_view(), h.app.page), (Some(View::Work), page), "滚轮不误切页面");
    h.click_text("全部页面");
    settle(&mut h);
    assert_eq!(h.app.office_view(), None);
    assert!(h.app.open && (h.app.w.pos - PW).abs() < 1.0);
    h.app.show_page(TODO_PAGE);
    assert_eq!((h.app.office_view(), h.app.page), (None, TODO_PAGE));
}

#[test]
fn quick_input_adds_searches_and_leaves() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = office();
    h.office_hotkey_pressed = true;
    settle(&mut h);
    assert_eq!(h.app.office_view(), Some(View::Quick));
    assert!(h.app.open && h.app.is_editing());
    assert!(h.cmds.iter().any(|cmd| matches!(cmd, Cmd::Focus)), "快捷键唤出后要拿到键盘");
    h.frame(vec![egui::Event::Text("明天下午三点 交周报".into())]);
    h.frame(vec![]);
    assert!(shown(&h, "明天 15:00") && shown(&h, "交周报"));
    shot(&mut h, "quick-new", "09:41");
    h.frame(vec![key(egui::Key::Enter)]);
    h.frame(vec![]);
    let item = &h.app.todos.items[0];
    assert_eq!((item.text.as_str(), item.due.as_deref()), ("交周报", Some("2026-10-29 15:00")));
    for _ in 0..240 { h.frame(vec![]); }
    assert!(!h.app.open && !h.app.is_editing(), "记完自动收起");

    // 搜索：方向键选到日程，回车打开日程页。
    h.office_hotkey_pressed = true;
    settle(&mut h);
    h.frame(vec![egui::Event::Text("排期".into())]);
    h.frame(vec![]);
    shot(&mut h, "quick-search", "09:41");
    h.frame(vec![key(egui::Key::ArrowDown)]);
    h.frame(vec![key(egui::Key::Enter)]);
    h.frame(vec![]);
    assert_eq!((h.app.office_view(), h.app.page), (None, crate::app::CALENDAR_PAGE));
    assert_eq!(h.app.todos.items.iter().filter(|item| item.text == "排期").count(), 0);

    // 从工作台进入时 Esc 返回工作台，不留下内容。
    open(&mut h);
    h.app.office_quick();
    settle(&mut h);
    h.frame(vec![egui::Event::Text("半句话".into())]);
    h.frame(vec![key(egui::Key::Escape)]);
    h.frame(vec![]);
    assert_eq!((h.app.office_view(), h.app.is_editing()), (Some(View::Work), false));
    assert!(!h.app.todos.items.iter().any(|item| item.text.contains("半句话")));
}

#[test]
fn guard_holds_private_alerts_and_hands_them_back() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = office();
    let saved = h.app.settings.exclude_from_capture;
    h.app.office_toggle_protection();
    h.frame(vec![]);
    assert!(h.app.office_protecting() && h.app.office_capture_changed(true));
    h.app.new_mail_alert("陈珂：合同修改稿请确认".into());
    h.app.mail_code_alert("a@example.com".into(), 7, "验证码 482913".into());
    h.app.meeting_alert(event("排期对齐", TODAY, "10:20", "11:00", None).event, "本机日程".into(), crate::app::CALENDAR_PAGE);
    assert_eq!(h.app.office.missed.len(), 2);
    assert!(h.app.alerts.iter().all(|alert| alert.meeting.is_some()) && h.app.alerts.len() == 1, "会议提醒照常出现");
    assert!(!h.app.history.iter().any(|alert| alert.body.contains("482913")));
    assert_eq!(h.app.settings.exclude_from_capture, saved, "不改动用户自己的截屏隐藏设置");
    h.app.alerts.clear();
    h.app.office_toggle_protection();
    h.frame(vec![]);
    assert!(h.app.office_capture_changed(false));
    assert!(h.app.alerts.iter().chain(h.app.notice.iter()).any(|alert| alert.title == crate::office::RECAP_TITLE));
    h.app.notice = None;
    h.app.alerts.clear();
    h.app.office_open_default();
    h.app.expand_page();
    h.app.hold_open = true;
    settle(&mut h);
    assert_eq!(h.app.office_view(), Some(View::Recap));
    assert!(shown(&h, "合同修改稿"));
    shot(&mut h, "recap", "09:41");
    h.click_text("都看过了");
    assert!(h.app.office.missed.is_empty() && h.app.office_view() == Some(View::Work));

    // 会议软件占用麦克风时自动开启；手动关掉后，本次通话内不再打开。
    h.app.settings.office_auto_protect = true;
    h.app.office.call.store(true, std::sync::atomic::Ordering::Relaxed);
    h.frame(vec![]);
    assert!(h.app.office_protecting());
    h.app.office_toggle_protection();
    h.frame(vec![]);
    assert!(!h.app.office_protecting());
    h.app.office.call.store(false, std::sync::atomic::Ordering::Relaxed);
    h.frame(vec![]);
    h.app.office.call.store(true, std::sync::atomic::Ordering::Relaxed);
    h.frame(vec![]);
    assert!(h.app.office_protecting(), "下一次通话重新生效");
}

#[test]
fn wrap_up_postpones_only_due_one_off_tasks_and_writes_a_report() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = office();
    h.app.todos.items.push(TodoItem { repeat: crate::model::REPEAT_ALL, ..todo("写日志", Some("2026-10-01 18:00")) });
    h.app.todos.items.push(todo("下周体检", Some("2026-11-03 09:00")));
    h.app.settings.office_wrap = true;
    h.app.settings.office_off_work = 18 * 60;
    h.frame_at_clock(vec![], 60.0, "17:59:00");
    assert!(!h.app.history.iter().any(|alert| alert.title == crate::office::WRAP_TITLE));
    h.t += 2.0;
    h.frame_at_clock(vec![], 60.0, "18:00:00");
    let count = |h: &H| h.app.history.iter().filter(|alert| alert.title == crate::office::WRAP_TITLE).count();
    assert_eq!(count(&h), 1);
    h.t += 2.0;
    h.frame_at_clock(vec![], 60.0, "18:01:00");
    assert_eq!(count(&h), 1, "一天只提醒一次");
    h.app.office_open(View::Wrap);
    h.app.hold_open = true;
    settle(&mut h);
    shot(&mut h, "wrap", "18:05");
    let env = Env { t: h.t, clock: "18:05:00".into(), today: TODAY.into(), ..Default::default() };
    let report = h.app.office_report(&env);
    for text in ["2026-10-28 日报", "1. 核对供应商报价", "09:30 产品方案评审", "10:00 和设计确认图标"] { assert!(report.contains(text), "{report}"); }
    h.click_text("复制日报");
    assert!(h.cmds.iter().any(|cmd| matches!(cmd, Cmd::Copy(text) if text.contains("日报"))));
    h.click_text("到期的顺延到明天");
    let due = |text: &str| h.app.todos.items.iter().find(|item| item.text == text).unwrap().due.clone();
    assert_eq!(due("交三季度预算表").as_deref(), Some("2026-10-29 11:30"));
    assert_eq!(due("回复陈珂的合同修改").as_deref(), Some("2026-10-29 17:00"));
    assert_eq!(due("预订周五会议室"), None);
    assert_eq!(due("写日志").as_deref(), Some("2026-10-01 18:00"));
    assert_eq!(due("下周体检").as_deref(), Some("2026-11-03 09:00"));
}

#[test]
fn running_meeting_shows_progress_and_warns_before_it_ends() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = office();
    assert_eq!(h.app.office.meeting, Some((at(TODAY, "09:30"), at(TODAY, "10:15"))));
    shot(&mut h, "meeting-line", "09:55");
    h.t += 2.0;
    h.frame_at_clock(vec![], 60.0, "10:11:00");
    let ending: Vec<_> = h.app.history.iter().filter(|alert| alert.title == crate::office::ENDING_TITLE).map(|alert| alert.body.clone()).collect();
    assert_eq!(ending, ["还有 4 分钟，接着是 排期对齐"]);
    h.t += 2.0;
    h.frame_at_clock(vec![], 60.0, "10:12:00");
    assert_eq!(h.app.history.iter().filter(|alert| alert.title == crate::office::ENDING_TITLE).count(), 1);
}

#[test]
fn office_settings_and_daylight_round_trip() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = office();
    h.app.settings.office_size = Size::Full;
    h.app.settings.office_off_work = 1110;
    h.app.settings.office_hotkey = "Ctrl+Alt+K".into();
    h.app.settings.skin = Skin::Daylight;
    h.app.settings.daylight_scene = crate::daylight::Scene::Rain;
    h.app.settings.save();
    let loaded = crate::model::Settings::load();
    assert!(loaded.office_mode && !loaded.office_auto_protect && !loaded.office_wrap);
    assert_eq!((loaded.office_size, loaded.office_off_work, loaded.office_hotkey.as_str()), (Size::Full, 1110, "Ctrl+Alt+K"));
    assert_eq!((loaded.skin, loaded.daylight_scene), (Skin::Daylight, crate::daylight::Scene::Rain));
}

#[test]
fn daylight_renders_every_scene_in_both_shapes() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for scene in crate::daylight::Scene::ALL {
        for shape in IslandShape::ALL {
            let mut h = office();
            h.app.settings.skin = Skin::Daylight;
            h.app.settings.island_shape = shape;
            h.app.settings.daylight_scene = scene;
            let name = format!("daylight-{}-{shape:?}", scene.key());
            shot(&mut h, &format!("{name}-bar"), "09:41");
            open(&mut h);
            assert!(shown(&h, "工作台") && h.app.daylight.sun.iter().any(|&v| v > 0.1));
            shot(&mut h, &name, "09:41");
        }
    }
}
