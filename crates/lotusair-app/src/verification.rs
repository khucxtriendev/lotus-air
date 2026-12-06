use crate::{engine, windows_audio};
use lotusair_bluetooth::BluetoothManager;
use lotusair_core::models::NoiseControlMode;
use serde_json::json;
use std::{sync::Arc, time::Duration};

/// Run after driver installation/reboot. Success requires actual AAP responses,
/// including every listening mode, then restoration of the original mode.
pub async fn run() {
    let path = engine::data_dir().join("readiness.json");
    let mut report = json!({"hardware_control_ready":false,"phase":"starting","checks":{}});
    let _ = std::fs::write(&path, serde_json::to_vec_pretty(&report).unwrap());
    let result = verify(&mut report).await;
    match result {
        Ok(()) => {
            report["hardware_control_ready"] = json!(true);
            report["phase"] = json!("verified");
        }
        Err(error) => {
            report["phase"] = json!("blocked");
            report["error"] = json!(error);
        }
    }
    let _ = std::fs::write(&path, serde_json::to_vec_pretty(&report).unwrap());
}

async fn verify(report: &mut serde_json::Value) -> Result<(), String> {
    crate::assets::decode_scaled_rgba(crate::assets::EARBUDS_PNG, 284)
        .map_err(str::to_string)?;
    crate::assets::decode_scaled_rgba(crate::assets::CASE_PNG, 284).map_err(str::to_string)?;
    report["checks"]["embedded_artwork"] = json!(true);
    let outputs = windows_audio::get_audio_outputs()?;
    report["checks"]["audio_outputs"] = json!(outputs.len());
    let original_volume = windows_audio::get_windows_volume()?;
    let target = if original_volume > 0 {
        original_volume - 1
    } else {
        1
    };
    let volume_result = (|| {
        windows_audio::set_windows_volume(target)?;
        if windows_audio::get_windows_volume()? != target {
            return Err("Volume update was not applied".into());
        }
        Ok::<_, String>(())
    })();
    let restored_volume = windows_audio::set_windows_volume(original_volume);
    volume_result?;
    restored_volume?;
    report["checks"]["volume_write_read_restore"] = json!(true);

    let (manager, _) = BluetoothManager::new();
    let manager = Arc::new(manager);
    manager.start().await;
    report["phase"] = json!("waiting_for_airpods");
    let _ = std::fs::write(
        engine::data_dir().join("readiness.json"),
        serde_json::to_vec_pretty(report).unwrap(),
    );
    let deadline = tokio::time::Instant::now() + Duration::from_secs(90);
    let original = loop {
        if manager.get_current_state().await.connected {
            if let Some(mode) = manager.confirmed_noise_mode().await {
                break mode;
            }
        }
        if tokio::time::Instant::now() >= deadline {
            let _ = manager.disconnect_device().await;
            return Err("No verified AAP session/listening-mode report. Connect and wear both AirPods, then retry verification.".into());
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    };
    report["checks"]["aap_handshake"] = json!(true);
    report["original_noise_mode"] = json!(original.to_u8());
    let modes = [
        NoiseControlMode::Transparency,
        NoiseControlMode::Adaptive,
        NoiseControlMode::NoiseCancellation,
        NoiseControlMode::Off,
    ];
    let mut result = Ok(());
    for mode in modes {
        match manager.set_noise_mode(mode).await {
            Ok(()) => report["checks"][format!("noise_mode_{}", mode.to_u8())] = json!(true),
            Err(error) => {
                result = Err(error);
                break;
            }
        }
    }
    let restore = manager.set_noise_mode(original).await;
    report["checks"]["original_mode_restored"] = json!(restore.is_ok());
    let _ = manager.disconnect_device().await;
    result?;
    restore?;
    Ok(())
}
