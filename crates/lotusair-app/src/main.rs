#![windows_subsystem = "windows"]
mod assets;
mod engine;
mod verification;
mod windows_audio;
use engine::{Command, Engine, Snapshot};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::atomic::Ordering,
    time::{Duration, Instant},
};
use tokio::sync::mpsc::Sender;
slint::include_modules!();

struct Ui {
    engine: Engine,
    panel: RefCell<Option<LotusWindow>>,
    popup: RefCell<Option<LotusWindow>>,
    artwork_target_px: Cell<u32>,
    popup_started: Cell<Option<Instant>>,
    popup_closing: Cell<Option<Instant>>,
    popup_generation: Cell<u64>,
    last_panel_used: Cell<Instant>,
    animation_timer: slint::Timer,
    focus_timer: slint::Timer,
    panel_opened: Cell<Instant>,
    panel_had_focus: Cell<bool>,
}
fn send(tx: &Sender<Command>, command: Command) {
    if let Err(error) = tx.try_send(command) {
        tracing::warn!(%error, "Action queue full");
    }
}
impl Ui {
    fn show_panel(self: &Rc<Self>, settings: bool) {
        self.engine.visible.store(true, Ordering::Relaxed);
        self.last_panel_used.set(Instant::now());
        if self.panel.borrow().is_none() {
            match LotusWindow::new() {
                Ok(window) => {
                    self.bind(&window);
                    *self.panel.borrow_mut() = Some(window);
                }
                Err(error) => {
                    tracing::error!(%error);
                    return;
                }
            }
        }
        let snapshot = self.engine.snapshot.lock().unwrap().clone();
        let panel = self.panel.borrow();
        let window = panel.as_ref().unwrap();
        window.set_settings(settings);
        window.set_new_name(snapshot.state.name.clone().into());
        update(window, &snapshot, true);
        window.set_panel_progress(0.0);
        let _ = window.show();
        let opening = window.as_weak();
        slint::Timer::single_shot(Duration::from_millis(16), move || {
            if let Some(window) = opening.upgrade() {
                window.set_panel_progress(1.0);
            }
        });
        self.panel_opened.set(Instant::now());
        self.panel_had_focus.set(false);
        let context = Rc::downgrade(self);
        self.focus_timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(100),
            move || {
                if let Some(ui) = context.upgrade() {
                    if let Some(panel) = ui.panel.borrow().as_ref() {
                        if !panel.window().is_visible() {
                            ui.focus_timer.stop();
                            return;
                        }
                        let mouse = unsafe {
                            windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(1)
                        } as u16;
                        if ui.panel_opened.get().elapsed() < Duration::from_millis(250) {
                            return;
                        }
                        unsafe {
                            use windows::Win32::UI::WindowsAndMessaging::{
                                GetForegroundWindow, GetWindowThreadProcessId,
                            };
                            let foreground = GetForegroundWindow();
                            let mut owner = 0;
                            GetWindowThreadProcessId(foreground, Some(&mut owner));
                            if owner == std::process::id() {
                                ui.panel_had_focus.set(true);
                            }
                            let mut outside_click = false;
                            if mouse & 0x8001 != 0 {
                                use raw_window_handle::{HasWindowHandle, RawWindowHandle};
                                use windows::Win32::{
                                    Foundation::{HWND, POINT, RECT},
                                    UI::WindowsAndMessaging::{GetCursorPos, GetWindowRect},
                                };
                                if let Ok(handle) = panel.window().window_handle().window_handle() {
                                    if let RawWindowHandle::Win32(raw) = handle.as_raw() {
                                        let mut bounds = RECT::default();
                                        let mut point = POINT::default();
                                        let _ = GetWindowRect(
                                            HWND(raw.hwnd.get() as *mut _),
                                            &mut bounds,
                                        );
                                        let _ = GetCursorPos(&mut point);
                                        outside_click = point.x < bounds.left
                                            || point.x >= bounds.right
                                            || point.y < bounds.top
                                            || point.y >= bounds.bottom;
                                    }
                                }
                            }
                            if outside_click
                                || (owner != 0
                                    && owner != std::process::id()
                                    && ui.panel_had_focus.get())
                            {
                                ui.hide_panel();
                            }
                        }
                    }
                }
            },
        );
        let weak = window.as_weak();
        slint::Timer::single_shot(Duration::from_millis(80), move || {
            if let Some(w) = weak.upgrade() {
                configure_window(&w, false);
            }
        });
    }
    fn show_popup(self: &Rc<Self>) {
        if self.popup.borrow().is_none() {
            match LotusWindow::new() {
                Ok(window) => {
                    window.set_popup(true);
                    window.set_reveal(0.0);
                    self.bind(&window);
                    *self.popup.borrow_mut() = Some(window);
                }
                Err(error) => {
                    tracing::error!(%error);
                    return;
                }
            }
        }
        let snapshot = self.engine.snapshot.lock().unwrap().clone();
        let popup = self.popup.borrow();
        let window = popup.as_ref().unwrap();
        update(window, &snapshot, true);
        self.ensure_popup_artwork(window);
        window.set_reveal(0.0);
        self.popup_started.set(Some(Instant::now()));
        self.popup_closing.set(None);
        let _ = window.show();
        let weak = window.as_weak();
        let ui_weak = Rc::downgrade(self);
        slint::Timer::single_shot(Duration::from_millis(80), move || {
            if let Some(w) = weak.upgrade() {
                configure_window(&w, true);
                if let Some(ui) = ui_weak.upgrade() {
                    ui.ensure_popup_artwork(&w);
                }
            }
        });
        let context = Rc::downgrade(self);
        self.animation_timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(16),
            move || {
                if let Some(ui) = context.upgrade() {
                    if let Some(popup) = ui.popup.borrow().as_ref() {
                        if popup.window().is_visible() {
                            if let Some(closing) = ui.popup_closing.get() {
                                let t = closing.elapsed().as_secs_f32() / 0.18;
                                popup.set_reveal((1.0 - t).max(0.0));
                                if t >= 1.0 {
                                    let _ = popup.hide();
                                    ui.popup_started.set(None);
                                    ui.popup_closing.set(None);
                                    ui.animation_timer.stop();
                                }
                                return;
                            }
                            let t = ui
                                .popup_started
                                .get()
                                .map(|s| s.elapsed().as_secs_f32())
                                .unwrap_or(0.0);
                            let spring = 1.0 - (-10.0 * t).exp() * (14.0 * t).cos();
                            popup.set_reveal(spring);
                            popup.set_float_offset((t * std::f32::consts::TAU / 3.4).sin() * 2.8);
                            popup.set_countdown((1.0 - t / 7.0).max(0.0));
                        } else {
                            ui.animation_timer.stop();
                        }
                    }
                }
            },
        );
    }
    fn ensure_popup_artwork(&self, window: &LotusWindow) {
        let target_px = (142.0 * window.window().scale_factor().max(1.0)).round() as u32;
        if self.artwork_target_px.get() == target_px {
            return;
        }
        let decode = |bytes: &[u8]| -> Option<slint::Image> {
            match assets::decode_scaled_rgba(bytes, target_px) {
                Ok((w, h, raw)) => {
                    let pixels =
                        slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&raw, w, h);
                    Some(slint::Image::from_rgba8(pixels))
                }
                Err(error) => {
                    tracing::error!(error, "Bundled artwork");
                    None
                }
            }
        };
        if let (Some(earbuds), Some(case)) =
            (decode(assets::EARBUDS_PNG), decode(assets::CASE_PNG))
        {
            window.set_earbuds_artwork(earbuds);
            window.set_case_artwork(case);
            self.artwork_target_px.set(target_px);
        }
    }
    fn close_popup(&self) {
        if self.popup_closing.get().is_none() {
            self.popup_closing.set(Some(Instant::now()));
        }
    }
    fn hide_panel(&self) {
        if let Some(panel) = self.panel.borrow().as_ref() {
            panel.set_panel_progress(0.0);
            let weak = panel.as_weak();
            slint::Timer::single_shot(Duration::from_millis(190), move || {
                if let Some(panel) = weak.upgrade() {
                    if panel.get_panel_progress() < 0.01 {
                        let _ = panel.hide();
                    }
                }
            });
        }
        self.last_panel_used.set(Instant::now());
        self.focus_timer.stop();
    }
    fn bind(self: &Rc<Self>, w: &LotusWindow) {
        let weak = w.as_weak();
        let context = Rc::downgrade(self);
        w.on_dismiss(move || {
            if let Some(window) = weak.upgrade() {
                if let Some(ui) = context.upgrade() {
                    if !window.get_popup() {
                        ui.hide_panel();
                        return;
                    }
                    ui.close_popup();
                    ui.last_panel_used.set(Instant::now());
                }
            }
        });
        w.window()
            .on_close_requested(|| slint::CloseRequestResponse::HideWindow);
        macro_rules! bind {
            ($method:ident, $variant:expr) => {{
                let tx = self.engine.tx.clone();
                w.$method(move || send(&tx, $variant));
            }};
        }
        bind!(on_takeover, Command::Takeover);
        bind!(on_fit_test, Command::Fit);
        bind!(on_disconnect, Command::Disconnect);
        bind!(on_diagnostics, Command::Diagnose);
        let tx = self.engine.tx.clone();
        w.on_set_mode(move |v| send(&tx, Command::Noise(v as u8)));
        let context = Rc::downgrade(self);
        let weak = w.as_weak();
        w.on_set_volume(move |v| {
            if let Some(ui) = context.upgrade() {
                let generation = ui.engine.request_volume(v.round().clamp(0., 100.) as u8);
                let volume = ui.engine.volume.clone();
                let weak = weak.clone();
                slint::Timer::single_shot(Duration::from_millis(200), move || {
                    if volume.generation.load(Ordering::SeqCst) == generation {
                        if let Some(window) = weak.upgrade() {
                            window.set_volume_editing(false);
                        }
                    }
                });
            }
        });
        let tx = self.engine.tx.clone();
        w.on_set_adaptive(move |v| send(&tx, Command::Adaptive(v.round().clamp(0., 100.) as u8)));
        let tx = self.engine.tx.clone();
        w.on_set_case_volume(move |v| {
            send(&tx, Command::CaseVolume(v.round().clamp(0., 100.) as u8))
        });
        let tx = self.engine.tx.clone();
        w.on_select_output(move |v| send(&tx, Command::Output(v.into())));
        let tx = self.engine.tx.clone();
        w.on_media(move |v| send(&tx, Command::Media(v.into())));
        let tx = self.engine.tx.clone();
        w.on_toggle_option(move |key, value| send(&tx, Command::Toggle(key.into(), value)));
        let tx = self.engine.tx.clone();
        w.on_rename(move |v| send(&tx, Command::Rename(v.into())));
        let tx = self.engine.tx.clone();
        w.on_set_spatial(move |v| send(&tx, Command::Spatial(v)));
        let tx = self.engine.tx.clone();
        w.on_set_stem(move |side, index| send(&tx, Command::Stem(side.into(), index)));
        let tx = self.engine.tx.clone();
        w.on_set_cycle(move |a, b, c, d| send(&tx, Command::Cycle(a, b, c, d)));
    }
    fn tick(self: &Rc<Self>) {
        let snapshot = self.engine.snapshot.lock().unwrap().clone();
        if snapshot.popup_generation != self.popup_generation.get() {
            self.popup_generation.set(snapshot.popup_generation);
            self.show_popup();
        }
        let mut visible = false;
        if let Some(w) = self.panel.borrow().as_ref() {
            if w.window().is_visible() {
                update(w, &snapshot, false);
                visible = true;
            }
        }
        if let Some(w) = self.popup.borrow().as_ref() {
            if w.window().is_visible() {
                update(w, &snapshot, false);
                if self
                    .popup_started
                    .get()
                    .is_some_and(|t| t.elapsed() > Duration::from_secs(7))
                {
                    self.close_popup();
                }
            }
        }
        self.engine.visible.store(visible, Ordering::Relaxed);
        if visible {
            self.last_panel_used.set(Instant::now());
        }
        if !visible
            && self.popup_started.get().is_none()
            && self.last_panel_used.get().elapsed() > Duration::from_secs(15)
        {
            self.panel.borrow_mut().take();
            self.popup.borrow_mut().take();
            self.artwork_target_px.set(0);
        }
    }
}
fn update(w: &LotusWindow, s: &Snapshot, full: bool) {
    w.set_device_name(s.state.name.clone().into());
    w.set_connected(s.connected);
    w.set_engine_ready(s.state.connected);
    w.set_engine_status(if s.state.connected {
        "Engine điều khiển đã kết nối".into()
    } else {
        s.driver_status.clone().into()
    });
    w.set_message(s.message.clone().into());
    w.set_busy(s.busy);
    w.set_mode(if s.state.connected {
        s.state.noise_mode.to_u8() as i32
    } else {
        0
    });
    fn level(v: Option<u8>) -> SharedString {
        v.map(|v| format!("{v}%")).unwrap_or("—".into()).into()
    }
    w.set_left_percent(s.state.battery.left.level.unwrap_or(0) as i32);
    w.set_right_percent(s.state.battery.right.level.unwrap_or(0) as i32);
    w.set_case_percent(s.state.battery.case.level.unwrap_or(0) as i32);
    w.set_left_level(level(s.state.battery.left.level));
    w.set_right_level(level(s.state.battery.right.level));
    w.set_case_level(level(s.state.battery.case.level));
    w.set_left_charging(s.state.battery.left.is_charging);
    w.set_right_charging(s.state.battery.right.is_charging);
    w.set_case_charging(s.state.battery.case.is_charging);
    if full || !w.get_volume_editing() {
        w.set_volume(s.volume as f32);
    }
    if full || !w.get_adaptive_editing() {
        w.set_adaptive(s.state.features.adaptive_audio_blend as f32);
    }
    if full || !w.get_case_editing() {
        w.set_case_volume(s.state.features.case_chime_volume as f32);
    }
    w.set_conversation(s.state.features.conversational_awareness);
    w.set_spatial(match s.state.features.spatial_audio_mode {
        lotusair_core::models::SpatialAudioMode::Off => 0,
        lotusair_core::models::SpatialAudioMode::Fixed => 1,
        lotusair_core::models::SpatialAudioMode::HeadTracked => 2,
    });
    w.set_media_title(s.title.clone().into());
    w.set_media_artist(s.artist.clone().into());
    w.set_playing(s.playing);
    let rows: Vec<_> = s
        .outputs
        .iter()
        .map(|(name, id, selected)| Output {
            name: name.clone().into(),
            id: id.clone().into(),
            selected: *selected,
        })
        .collect();
    let old = w.get_outputs();
    if old.row_count() != rows.len()
        || rows
            .iter()
            .enumerate()
            .any(|(i, r)| old.row_data(i).as_ref() != Some(r))
    {
        w.set_outputs(ModelRc::new(VecModel::from(rows)));
    }
    let f = &s.state.features;
    let options = vec![
        (
            "conversation",
            "Nhận biết cuộc hội thoại",
            f.conversational_awareness,
            true,
        ),
        (
            "personalized",
            "Âm lượng cá nhân hóa",
            f.personalized_volume,
            true,
        ),
        ("loud", "Giảm âm thanh lớn", f.loud_noise_reduction, true),
        ("ear", "Tự động phát hiện tai", f.auto_ear_detection, true),
        ("one_bud", "Chống ồn với một tai", f.one_bud_anc, true),
        ("head", "Cử chỉ đầu", f.head_gestures, true),
        ("case", "Âm thanh hộp sạc", f.case_charging_sounds, true),
        (
            "keep",
            "Duy trì kênh điều khiển",
            f.keep_alive_connection,
            false,
        ),
        (
            "auto",
            "Tự kết nối khi chọn AirPods",
            f.auto_takeover,
            false,
        ),
    ]
    .into_iter()
    .map(|(key, label, value, hardware)| Setting {
        key: key.into(),
        label: label.into(),
        value,
        hardware,
    })
    .collect::<Vec<_>>();
    let old = w.get_options();
    if old.row_count() != options.len()
        || options
            .iter()
            .enumerate()
            .any(|(i, r)| old.row_data(i).as_ref() != Some(r))
    {
        w.set_options(ModelRc::new(VecModel::from(options)));
    }
    if full {
        use lotusair_core::models::{SpatialAudioMode, StemAction};
        let action = |a| match a {
            StemAction::CycleNoiseModes => 0,
            StemAction::SiriOrAssistant => 1,
            StemAction::PlayPause => 2,
        };
        w.set_left_action(action(f.stem_press_left));
        w.set_right_action(action(f.stem_press_right));
        w.set_spatial(match f.spatial_audio_mode {
            SpatialAudioMode::Off => 0,
            SpatialAudioMode::Fixed => 1,
            SpatialAudioMode::HeadTracked => 2,
        });
        w.set_cycle_anc(f.cycle_modes.anc);
        w.set_cycle_adaptive(f.cycle_modes.adaptive);
        w.set_cycle_transparency(f.cycle_modes.transparency);
        w.set_cycle_off(f.cycle_modes.off);
    }
}
fn configure_window(w: &LotusWindow, popup: bool) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::{
        Foundation::{HWND, RECT},
        UI::WindowsAndMessaging::*,
    };
    let window = w.window();
    let scale = window.scale_factor();
    unsafe {
        if let Ok(handle) = window.window_handle().window_handle() {
            if let RawWindowHandle::Win32(handle) = handle.as_raw() {
                let hwnd = HWND(handle.hwnd.get() as *mut _);
                let monitor = windows::Win32::Graphics::Gdi::MonitorFromWindow(
                    hwnd,
                    windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTONEAREST,
                );
                let mut info = windows::Win32::Graphics::Gdi::MONITORINFO::default();
                info.cbSize = std::mem::size_of_val(&info) as u32;
                if windows::Win32::Graphics::Gdi::GetMonitorInfoW(monitor, &mut info).as_bool() {
                    let mut rect = RECT::default();
                    let _ = GetWindowRect(hwnd, &mut rect);
                    let width = rect.right - rect.left;
                    let height =
                        (rect.bottom - rect.top).min(info.rcWork.bottom - info.rcWork.top - 24);
                    let _ = SetWindowPos(
                        hwnd,
                        HWND_TOPMOST,
                        info.rcWork.right - width - 14,
                        info.rcWork.bottom - height - 14,
                        width,
                        height,
                        SWP_NOACTIVATE,
                    );
                    tracing::info!(
                        ?rect,
                        scale,
                        width,
                        height,
                        work_right = info.rcWork.right,
                        work_bottom = info.rcWork.bottom,
                        "Position Slint window"
                    );
                }
                let mut style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
                style |= WS_EX_TOOLWINDOW.0;
                style &= !WS_EX_APPWINDOW.0;
                if popup {
                    style |= WS_EX_NOACTIVATE.0;
                } else {
                    style &= !WS_EX_NOACTIVATE.0;
                }
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style as isize);
                let no_border = 0xFFFFFFFEu32;
                let _ = windows::Win32::Graphics::Dwm::DwmSetWindowAttribute(
                    hwnd,
                    windows::Win32::Graphics::Dwm::DWMWA_BORDER_COLOR,
                    &no_border as *const _ as *const _,
                    4,
                );
                if popup {
                    let mut bounds = RECT::default();
                    let _ = GetWindowRect(hwnd, &mut bounds);
                    let diameter = (56.0 * scale) as i32;
                    let region = windows::Win32::Graphics::Gdi::CreateRoundRectRgn(
                        0,
                        0,
                        bounds.right - bounds.left + 1,
                        bounds.bottom - bounds.top + 1,
                        diameter,
                        diameter,
                    );
                    windows::Win32::Graphics::Gdi::SetWindowRgn(hwnd, region, true);
                }
                if !popup {
                    let _ = SetForegroundWindow(hwnd);
                }
                let corner = 2i32;
                let _ = windows::Win32::Graphics::Dwm::DwmSetWindowAttribute(
                    hwnd,
                    windows::Win32::Graphics::Dwm::DWMWA_WINDOW_CORNER_PREFERENCE,
                    &corner as *const _ as *const _,
                    4,
                );
            }
        }
    }
}
fn main() {
    let _ = std::fs::create_dir_all(engine::data_dir());
    let log_path = engine::data_dir().join("lotusair.log");
    if std::fs::metadata(&log_path).is_ok_and(|m| m.len() > 2 * 1024 * 1024) {
        let _ = std::fs::rename(&log_path, engine::data_dir().join("lotusair.previous.log"));
    }
    if let Ok(log) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(engine::data_dir().join("lotusair.log"))
    {
        let _ = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_max_level(tracing::Level::INFO)
            .with_writer(std::sync::Mutex::new(log))
            .try_init();
    }
    if std::env::args().any(|a| a == "--diagnose") {
        let _ = engine::diagnose();
        return;
    }
    if std::env::args().any(|a| a == "--verify-device") {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("Verification runtime");
        runtime.block_on(verification::run());
        return;
    }
    let show_event = unsafe {
        windows::Win32::System::Threading::CreateEventW(
            None,
            false,
            false,
            windows::core::w!("Local\\LotusAir.ShowPanel"),
        )
    }
    .ok();
    let _singleton = unsafe {
        use windows::{
            Win32::{Foundation::GetLastError, System::Threading::CreateMutexW},
            core::w,
        };
        let mutex = CreateMutexW(None, false, w!("Local\\LotusAir.Slint"));
        if GetLastError() == windows::Win32::Foundation::ERROR_ALREADY_EXISTS {
            if !std::env::args().any(|a| a == "--background") {
                if let Some(event) = show_event {
                    let _ = windows::Win32::System::Threading::SetEvent(event);
                }
            }
            return;
        }
        mutex.ok()
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("Async runtime");
    if std::env::args().any(|a| a == "--test-takeover") {
        runtime.block_on(async {
            let (manager, _) = lotusair_bluetooth::BluetoothManager::new();
            let result = engine::takeover(&std::sync::Arc::new(manager)).await;
            let _ = std::fs::write(
                engine::data_dir().join("takeover-test.txt"),
                format!("{result:?}"),
            );
        });
        return;
    }
    let ui = Rc::new(Ui {
        engine: engine::start(&runtime),
        panel: RefCell::new(None),
        popup: RefCell::new(None),
        artwork_target_px: Cell::new(0),
        popup_started: Cell::new(None),
        popup_closing: Cell::new(None),
        popup_generation: Cell::new(0),
        last_panel_used: Cell::new(Instant::now()),
        animation_timer: slint::Timer::default(),
        focus_timer: slint::Timer::default(),
        panel_opened: Cell::new(Instant::now()),
        panel_had_focus: Cell::new(false),
    });
    use slint::winit_030::winit::platform::windows::WindowAttributesExtWindows;
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("software".into())
        .with_winit_window_attributes_hook(|attributes| {
            attributes.with_skip_taskbar(true).with_decorations(false)
        })
        .select()
        .expect("Slint backend");
    let tray = LotusTray::new().expect("Slint tray");
    let context = ui.clone();
    tray.on_open(move || context.show_panel(false));
    let context = ui.clone();
    tray.on_settings(move || context.show_panel(true));
    let context = ui.clone();
    tray.on_preview(move || context.show_popup());
    let context = ui.clone();
    tray.on_takeover(move || {
        context.show_panel(false);
        send(&context.engine.tx, Command::Takeover);
    });
    let context = ui.clone();
    tray.on_mode(move |mode| {
        context.show_panel(false);
        send(&context.engine.tx, Command::Noise(mode as u8));
    });
    tray.on_quit(|| {
        let _ = slint::quit_event_loop();
    });
    let refresh = slint::Timer::default();
    let context = ui.clone();
    refresh.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(500),
        move || {
            if let Some(event) = show_event {
                if unsafe { windows::Win32::System::Threading::WaitForSingleObject(event, 0) }
                    == windows::Win32::Foundation::WAIT_OBJECT_0
                {
                    context.show_panel(false);
                }
            }
            context.tick();
        },
    );
    if !std::env::args().any(|a| a == "--background" || a == "--preview-popup") {
        ui.show_panel(false);
    }
    if std::env::args().any(|a| a == "--preview-popup") {
        ui.show_popup();
    }
    tracing::info!("LotusAir Slint started; no WebView2");
    if let Err(error) = slint::run_event_loop() {
        tracing::error!(%error,"Slint event loop");
    }
}
