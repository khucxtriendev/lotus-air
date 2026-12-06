use crate::windows_audio as audio;
use lotusair_bluetooth::BluetoothManager;
use lotusair_core::models::{AirPodsDeviceState, NoiseControlMode, SpatialAudioMode};
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::sync::mpsc;

#[derive(Clone, Default)]
pub struct Snapshot {
    pub state: AirPodsDeviceState,
    pub connected: bool,
    pub driver_status: String,
    pub outputs: Vec<(String, String, bool)>,
    pub volume: u8,
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub message: String,
    pub busy: bool,
    pub popup_generation: u64,
    pub media_settling_until: Option<std::time::Instant>,
}

#[derive(Debug)]
pub enum Command {
    Takeover,
    Noise(u8),
    Output(String),
    Media(String),
    Toggle(String, bool),
    Adaptive(u8),
    Rename(String),
    Spatial(i32),
    Stem(String, i32),
    Cycle(bool, bool, bool, bool),
    CaseVolume(u8),
    Fit,
    Disconnect,
    Diagnose,
}

pub struct Engine {
    pub snapshot: Arc<Mutex<Snapshot>>,
    pub visible: Arc<AtomicBool>,
    pub tx: mpsc::Sender<Command>,
    pub volume: Arc<VolumeControl>,
}

pub struct VolumeControl {
    pub generation: AtomicU64,
    pending: AtomicBool,
    tx: tokio::sync::watch::Sender<u8>,
}
impl Engine {
    pub fn request_volume(&self, value: u8) -> u64 {
        let mut snap = self.snapshot.lock().unwrap();
        let generation = self.volume.generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.volume.pending.store(true, Ordering::SeqCst);
        snap.volume = value;
        self.volume.tx.send_replace(value);
        generation
    }
}

pub fn data_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("LotusAir")
}

pub fn hidden_command(program: &str, args: &[&str]) -> Result<String, String> {
    use std::os::windows::process::CommandExt;
    let out = std::process::Command::new(program)
        .args(args)
        .creation_flags(0x08000000)
        .output()
        .map_err(|e| e.to_string())?;
    Ok(format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    ))
}

pub fn diagnose() -> Result<PathBuf, String> {
    let mut report = String::from("LotusAir Slint diagnostics\n");
    report.push_str(&format!(
        "NTPodsAAP:\n{}\n",
        hidden_command("sc.exe", &["query", "NTPodsAAP"])?
    ));
    report.push_str(&format!(
        "Driver:\n{}\n",
        hidden_command("sc.exe", &["query", "LotusAirL2CAP"])?
    ));
    report.push_str(&format!(
        "Driver config:\n{}\n",
        hidden_command("sc.exe", &["qc", "LotusAirL2CAP"])?
    ));
    report.push_str(&format!(
        "Bluetooth: {:?}\n",
        lotusair_driver::find_connected_airpods().map(|d| (d.name, d.connected))
    ));
    report.push_str(&format!(
        "Audio outputs: {:?}\n",
        audio::get_audio_outputs().map(|v| v
            .into_iter()
            .map(|o| (o.name, o.is_default))
            .collect::<Vec<_>>())
    ));
    let path = data_dir().join("diagnostics.txt");
    std::fs::create_dir_all(data_dir()).map_err(|e| e.to_string())?;
    std::fs::write(&path, report).map_err(|e| e.to_string())?;
    Ok(path)
}

pub fn start(runtime: &tokio::runtime::Runtime) -> Engine {
    let snapshot = Arc::new(Mutex::new(Snapshot::default()));
    let visible = Arc::new(AtomicBool::new(false));
    let (volume_tx, mut volume_rx) = tokio::sync::watch::channel(50u8);
    let volume = Arc::new(VolumeControl {
        generation: AtomicU64::new(0),
        pending: AtomicBool::new(false),
        tx: volume_tx,
    });
    let volume_worker = volume.clone();
    let volume_snap = snapshot.clone();
    runtime.spawn(async move {
        while volume_rx.changed().await.is_ok() {
            // Coalesce pointer events into the latest value, independent of slow Bluetooth commands.
            tokio::time::sleep(Duration::from_millis(16)).await;
            let (value, generation) = {
                let _snapshot = volume_snap.lock().unwrap();
                (
                    *volume_rx.borrow_and_update(),
                    volume_worker.generation.load(Ordering::SeqCst),
                )
            };
            let result =
                tokio::task::spawn_blocking(move || audio::set_windows_volume(value)).await;
            let mut snap = volume_snap.lock().unwrap();
            if generation == volume_worker.generation.load(Ordering::SeqCst) {
                volume_worker.pending.store(false, Ordering::SeqCst);
                match result {
                    Ok(Ok(())) => snap.volume = value,
                    Ok(Err(error)) => snap.message = error,
                    Err(error) => snap.message = error.to_string(),
                }
            }
        }
    });
    let volume_poll = volume.clone();
    let (tx, mut rx) = mpsc::channel(32);
    let auto_tx = tx.clone();
    let snap = snapshot.clone();
    let ui_visible = visible.clone();
    runtime.spawn(async move {
        let (manager, _) = BluetoothManager::new();
        let manager = Arc::new(manager);
        if let Ok(json) = std::fs::read_to_string(data_dir().join("device_state.json")) {
            if let Ok(saved) = serde_json::from_str::<AirPodsDeviceState>(&json) {
                let mut sm = manager.state_machine.lock().await;
                // Hardware-reported listening mode is deliberately not restored as live state.
                sm.state.features = saved.features;
            }
        }
        manager.start().await;
        let mut popup_rx = manager.subscribe_popup_events();
        let popup_snap = snap.clone();
        tokio::spawn(async move {
            loop {
                match popup_rx.recv().await {
                    Ok(_) => popup_snap.lock().unwrap().popup_generation += 1,
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => break,
                }
            }
        });
        let poll_mgr = manager.clone();
        let poll_snap = snap.clone();
        tokio::spawn(async move {
            let mut last_saved = String::new();
            let mut last_connected = None;
            let mut tick = 0u64;
            let mut missing_media = 0u8;
            let mut previous_default = None;
            let mut last_auto = std::time::Instant::now() - Duration::from_secs(20);
            loop {
                let state = poll_mgr.get_current_state().await;
                let connection =
                    tokio::task::spawn_blocking(|| lotusair_driver::find_connected_airpods())
                        .await
                        .ok()
                        .flatten();
                let connected = connection.as_ref().is_some_and(|d| d.connected);
                let driver = if tick % 10 == 0 {
                    let nt = hidden_command("sc.exe", &["query", "NTPodsAAP"]).unwrap_or_default();
                    if nt.contains("RUNNING") {
                        nt
                    } else {
                        hidden_command("sc.exe", &["query", "LotusAirL2CAP"]).unwrap_or_default()
                    }
                } else {
                    String::new()
                };
                let should_check =
                    ui_visible.load(Ordering::Relaxed) || state.features.auto_takeover;
                let volume_generation = volume_poll.generation.load(Ordering::SeqCst);
                let details = if should_check {
                    let outputs: Vec<_> = audio::get_audio_outputs()
                        .unwrap_or_default()
                        .into_iter()
                        .map(|o| (o.name, o.id, o.is_default))
                        .collect();
                    let volume = audio::get_windows_volume().unwrap_or(50);
                    let media = audio::get_current_media().await.ok().flatten();
                    Some((outputs, volume, media))
                } else {
                    None
                };
                {
                    let mut snap = poll_snap.lock().unwrap();
                    snap.state = state.clone();
                    if let Some(dev) = connection {
                        snap.state.name = dev.name;
                    }
                    snap.connected = connected;
                    if !driver.is_empty() {
                        snap.driver_status = if driver.contains("577") {
                            "Engine điều khiển bị chặn: chữ ký driver (577).".into()
                        } else if driver.contains("RUNNING") {
                            "Driver đã chạy; đang chờ kênh điều khiển AirPods.".into()
                        } else {
                            "Driver điều khiển chưa chạy. Xem chẩn đoán trong Cài đặt.".into()
                        };
                    }
                    if connected && last_connected == Some(false) {
                        snap.popup_generation += 1;
                    }
                    if let Some((outputs, volume, media)) = details {
                        let default_airpods = outputs.iter().any(|(name, _, selected)| {
                            *selected && airpods_output(name, &state.name)
                        });
                        if state.features.auto_takeover
                            && default_airpods
                            && previous_default == Some(false)
                            && !snap.busy
                            && last_auto.elapsed() > Duration::from_secs(15)
                        {
                            let _ = auto_tx.try_send(Command::Takeover);
                            last_auto = std::time::Instant::now();
                        }
                        previous_default = Some(default_airpods);
                        snap.outputs = outputs;
                        if !volume_poll.pending.load(Ordering::SeqCst)
                            && volume_generation == volume_poll.generation.load(Ordering::SeqCst)
                        {
                            snap.volume = volume;
                        }
                        if let Some(media) = media {
                            missing_media = 0;
                            snap.title = media.title;
                            snap.artist = media.artist;
                            if !snap
                                .media_settling_until
                                .is_some_and(|until| until > std::time::Instant::now())
                            {
                                snap.playing = media.playing;
                            }
                        } else if {
                            missing_media = missing_media.saturating_add(1);
                            missing_media >= 3
                        } {
                            snap.title = "Chưa có nội dung đang phát".into();
                            snap.artist.clear();
                            snap.playing = false;
                        }
                    }
                }
                let saved = serde_json::to_string(&state).unwrap_or_default();
                // Persist user options, not every BLE battery change.
                let key =
                    serde_json::to_string(&(&state.name, &state.features)).unwrap_or_default();
                if key != last_saved {
                    let _ = std::fs::create_dir_all(data_dir());
                    if std::fs::write(data_dir().join("device_state.json"), saved).is_ok() {
                        last_saved = key;
                    }
                }
                last_connected = Some(connected);
                tick = tick.wrapping_add(1);
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        });
        while let Some(command) = rx.recv().await {
            tracing::info!(?command, "User action");
            {
                let mut s = snap.lock().unwrap();
                s.busy = !matches!(&command, Command::Media(_) | Command::Diagnose);
                s.message.clear();
            }
            let toggling = matches!(&command,Command::Media(action) if action=="toggle");
            let was_playing = snap.lock().unwrap().playing;
            let result = execute(command, &manager).await;
            let mut s = snap.lock().unwrap();
            s.busy = false;
            if toggling && result.is_ok() {
                s.playing = !was_playing;
                s.media_settling_until =
                    Some(std::time::Instant::now() + Duration::from_millis(800));
            }
            if let Err(error) = result {
                tracing::warn!(%error);
                s.message = error;
            }
        }
    });
    Engine {
        snapshot,
        visible,
        tx,
        volume,
    }
}

async fn execute(command: Command, manager: &Arc<BluetoothManager>) -> Result<(), String> {
    match command {
        Command::Takeover => takeover(manager).await,
        Command::Noise(mode) => {
            manager
                .set_noise_mode(NoiseControlMode::from_u8(mode).map_err(|e| e.to_string())?)
                .await
        }
        Command::Output(id) => audio::set_default_audio_output(id).await,
        Command::Media(action) => audio::media_control(action).await,
        Command::Adaptive(v) => manager.set_adaptive_blend(v).await,
        Command::Rename(name) => {
            let name = name.trim();
            if name.is_empty() || name.len() > 64 {
                return Err("Tên cần từ 1 đến 64 byte UTF-8.".into());
            }
            manager.rename_device(name.into()).await
        }
        Command::Spatial(mode) => {
            manager
                .set_spatial_audio_mode(match mode {
                    1 => SpatialAudioMode::Fixed,
                    2 => SpatialAudioMode::HeadTracked,
                    _ => SpatialAudioMode::Off,
                })
                .await
        }
        Command::Stem(side, action) => {
            manager
                .set_stem_press_action(
                    side,
                    match action {
                        1 => "assistant",
                        2 => "playpause",
                        _ => "cycle",
                    }
                    .into(),
                )
                .await
        }
        Command::Cycle(a, b, c, d) => manager.set_cycle_modes(a, b, c, d).await,
        Command::CaseVolume(v) => manager.set_case_chime_volume(v).await,
        Command::Fit => Err(manager.run_acoustic_fit_test().await?),
        Command::Disconnect => {
            tokio::task::spawn_blocking(|| audio::trigger_airpods_a2dp_control(false))
                .await
                .map_err(|e| e.to_string())??;
            manager.disconnect_device().await
        }
        Command::Diagnose => Err(format!("Đã ghi: {}", diagnose()?.display())),
        Command::Toggle(key, value) => match key.as_str() {
            "conversation" => manager.toggle_conversational_awareness(value).await,
            "personalized" => manager.set_personalized_volume(value).await,
            "loud" => manager.set_loud_noise_reduction(value).await,
            "one_bud" => manager.set_one_bud_anc(value).await,
            "head" => manager.set_head_gestures(value).await,
            "ear" => manager.set_auto_ear_detection(value).await,
            "case" => manager.set_case_charging_sounds(value).await,
            "keep" => manager.set_keep_alive(value).await,
            "auto" => manager.set_auto_takeover(value).await,
            _ => Err("Tùy chọn không hợp lệ".into()),
        },
    }
}

pub fn airpods_output(name: &str, known: &str) -> bool {
    let name = name.to_lowercase();
    let known = known.to_lowercase();
    name.contains("airpod") || (!known.is_empty() && name.contains(&known))
}

pub async fn takeover(manager: &Arc<BluetoothManager>) -> Result<(), String> {
    manager.set_takeover_paused(true);
    struct Resume(Arc<BluetoothManager>);
    impl Drop for Resume {
        fn drop(&mut self) {
            self.0.set_takeover_paused(false);
        }
    }
    let _resume = Resume(manager.clone());
    manager.drop_stale_l2cap().await;
    let known = manager.get_current_state().await.name;
    let request = tokio::task::spawn_blocking(|| audio::trigger_airpods_a2dp_control(true))
        .await
        .map_err(|e| e.to_string())?;
    // A request may report failure even when Windows has already connected the endpoint.
    for _ in 0..60 {
        let outputs = audio::get_audio_outputs()?;
        let target = outputs
            .iter()
            .filter(|o| airpods_output(&o.name, &known))
            .max_by_key(|o| (!o.name.to_lowercase().contains("hands-free"), o.is_default));
        if let Some(output) = target {
            // Route directly, without bouncing through speakers or swallowing the result.
            audio::set_default_audio_output(output.id.clone()).await?;
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    Err(match request {
        Err(e)=>format!("Windows chưa kết nối được AirPods: {e}"),
        Ok(_)=>"Đã yêu cầu kết nối nhưng AirPods chưa sẵn sàng sau 12 giây. Kiểm tra tai nghe và Bluetooth iPhone.".into()
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn recognizes_renamed_airpods_without_matching_every_output() {
        assert!(super::airpods_output(
            "Tai nghe của KXT",
            "Tai nghe của KXT"
        ));
        assert!(super::airpods_output("Headphones (AirPods 4)", ""));
        assert!(!super::airpods_output("Speakers (Realtek)", ""));
    }
}
