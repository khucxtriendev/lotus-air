#[cfg(windows)]
mod ntpods;
use thiserror::Error;
use tracing::info;

#[derive(Error, Debug)]
pub enum DriverError {
    #[error("Native IOCTL 0x{operation:08x}: {message} (HRESULT 0x{hresult:08x})")]
    NativeIoctl {
        operation: u32,
        hresult: u32,
        message: String,
    },
    #[error("Failed to open driver device: {0}")]
    DeviceOpenFailed(String),

    #[error("IOCTL request failed: {0}")]
    IoctlFailed(String),

    #[error("Driver device not connected or not installed")]
    DriverNotFound,

    #[error("Failed to communicate with driver: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, DriverError>;

// IOCTL Definitions (matching Windows KMDF Driver CTL_CODE)
pub const IOCTL_LOTUSAIR_CONNECT: u32 = 0x00222000;
pub const IOCTL_LOTUSAIR_SEND: u32 = 0x00222004;
pub const IOCTL_LOTUSAIR_RECV: u32 = 0x00222008;
pub const IOCTL_LOTUSAIR_DISCONNECT: u32 = 0x0022200C;

#[repr(C, packed)]
pub struct ConnectL2capRequest {
    pub bt_address: u64,
    pub psm: u16,
    pub target_device_path: [u16; 260],
}

/// Tìm đường dẫn NT Device Interface (\??\BTHENUM#Dev_<ADDR>#...#{00f40965-e89d-4487-9890-87c3abb211f4})
/// để Kernel Driver LotusAirDriver.sys gửi trực tiếp BRB_L2CA_OPEN_CHANNEL tới BthPort/BthEnum PDO
#[cfg(windows)]
pub fn find_bth_device_interface_path(bt_address: u64) -> Option<String> {
    use windows::Win32::System::Registry::{
        HKEY, HKEY_LOCAL_MACHINE, KEY_READ, RegCloseKey, RegEnumKeyExW, RegOpenKeyExW,
    };
    use windows::core::PCWSTR;

    let subkey: Vec<u16> =
        r"SYSTEM\CurrentControlSet\Control\DeviceClasses\{00f40965-e89d-4487-9890-87c3abb211f4}"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();

    let addr_hex = format!("{:012X}", bt_address).to_lowercase();
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return None;
        }

        let mut index = 0u32;
        let mut found: Option<String> = None;
        loop {
            let mut name_buf = [0u16; 512];
            let mut name_len = name_buf.len() as u32;
            let res = RegEnumKeyExW(
                hkey,
                index,
                windows::core::PWSTR(name_buf.as_mut_ptr()),
                &mut name_len,
                None,
                windows::core::PWSTR::null(),
                None,
                None,
            );
            if res.is_err() {
                break;
            }
            let key_name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
            if key_name.to_lowercase().contains(&addr_hex) {
                let nt_path = if let Some(rest) = key_name.strip_prefix("##?#") {
                    format!(r"\??\{}", rest)
                } else {
                    key_name
                };
                found = Some(nt_path);
                break;
            }
            index += 1;
        }

        let _ = RegCloseKey(hkey);
        found
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectedAirPodsDevice {
    pub bt_address: u64,
    pub name: String,
    pub raw_name: String,
    pub connected: bool,
}

pub fn clean_airpods_display_name(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(stripped) = trimmed.strip_suffix(" - Find My") {
        stripped.trim().to_string()
    } else if let Some(stripped) = trimmed.strip_suffix("- Find My") {
        stripped.trim().to_string()
    } else {
        trimmed.to_string()
    }
}

/// Tìm tất cả địa chỉ MAC Bluetooth của các thiết bị Apple AirPods đã ghép đôi thông qua
/// Service UUID của Apple AAP Server ({74EC2172-0BAD-4D01-8F77-997B2BE0722A}) trong Windows Registry.
/// Giúp nhận diện AirPods ngay cả khi người dùng đổi tên thiết bị không còn chữ "AirPods".
#[cfg(windows)]
pub fn find_known_aap_bt_addresses() -> Vec<u64> {
    use windows::Win32::System::Registry::{
        HKEY, HKEY_LOCAL_MACHINE, KEY_READ, RegCloseKey, RegEnumKeyExW, RegOpenKeyExW,
    };
    use windows::core::{PCWSTR, PWSTR};

    let mut addrs = Vec::new();
    let root_path: Vec<u16> = r"SYSTEM\CurrentControlSet\Enum\BTHENUM"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        let mut h_bthenum = HKEY::default();
        if RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(root_path.as_ptr()),
            0,
            KEY_READ,
            &mut h_bthenum,
        )
        .is_err()
        {
            return addrs;
        }

        let mut idx = 0u32;
        loop {
            let mut sub_buf = [0u16; 256];
            let mut sub_len = sub_buf.len() as u32;
            if RegEnumKeyExW(
                h_bthenum,
                idx,
                PWSTR(sub_buf.as_mut_ptr()),
                &mut sub_len,
                None,
                PWSTR::null(),
                None,
                None,
            )
            .is_err()
            {
                break;
            }
            idx += 1;
            let sub_name = String::from_utf16_lossy(&sub_buf[..sub_len as usize]);
            if !sub_name
                .to_lowercase()
                .contains("74ec2172-0bad-4d01-8f77-997b2be0722a")
            {
                continue;
            }

            let sub_w: Vec<u16> = sub_name.encode_utf16().chain(std::iter::once(0)).collect();
            let mut h_svc = HKEY::default();
            if RegOpenKeyExW(h_bthenum, PCWSTR(sub_w.as_ptr()), 0, KEY_READ, &mut h_svc).is_ok() {
                let mut cidx = 0u32;
                loop {
                    let mut inst_buf = [0u16; 256];
                    let mut inst_len = inst_buf.len() as u32;
                    if RegEnumKeyExW(
                        h_svc,
                        cidx,
                        PWSTR(inst_buf.as_mut_ptr()),
                        &mut inst_len,
                        None,
                        PWSTR::null(),
                        None,
                        None,
                    )
                    .is_err()
                    {
                        break;
                    }
                    cidx += 1;
                    let inst = String::from_utf16_lossy(&inst_buf[..inst_len as usize]);
                    // Format: 7&CAE5BDA&0&70AE2A59B88C_C00000000 -> lấy phần 12 ký tự hex trước dấu '_'
                    if let Some(last_part) = inst.rsplit('&').next() {
                        let mac_hex = last_part.split('_').next().unwrap_or(last_part);
                        if mac_hex.len() == 12 {
                            if let Ok(addr) = u64::from_str_radix(mac_hex, 16) {
                                if !addrs.contains(&addr) {
                                    addrs.push(addr);
                                }
                            }
                        }
                    }
                }
                let _ = RegCloseKey(h_svc);
            }
        }

        let _ = RegCloseKey(h_bthenum);
    }
    addrs
}

/// Tìm thiết bị AirPods đã ghép đôi / đang kết nối trên Windows Bluetooth
pub fn find_connected_airpods() -> Option<ConnectedAirPodsDevice> {
    #[cfg(windows)]
    {
        use windows::Win32::Devices::Bluetooth::{
            BLUETOOTH_DEVICE_INFO, BLUETOOTH_DEVICE_SEARCH_PARAMS, BluetoothFindDeviceClose,
            BluetoothFindFirstDevice, BluetoothFindNextDevice,
        };
        use windows::Win32::Foundation::{BOOL, HANDLE};

        let known_aap_addrs = find_known_aap_bt_addresses();

        let search = BLUETOOTH_DEVICE_SEARCH_PARAMS {
            dwSize: std::mem::size_of::<BLUETOOTH_DEVICE_SEARCH_PARAMS>() as u32,
            fReturnAuthenticated: BOOL(1),
            fReturnRemembered: BOOL(1),
            fReturnUnknown: BOOL(0),
            fReturnConnected: BOOL(1),
            fIssueInquiry: BOOL(0),
            cTimeoutMultiplier: 0,
            hRadio: HANDLE::default(),
        };

        let mut info = BLUETOOTH_DEVICE_INFO::default();
        info.dwSize = std::mem::size_of::<BLUETOOTH_DEVICE_INFO>() as u32;

        let handle = unsafe { BluetoothFindFirstDevice(&search, &mut info) }.ok()?;
        let mut fallback: Option<ConnectedAirPodsDevice> = None;
        let mut connected_match: Option<ConnectedAirPodsDevice> = None;

        loop {
            let end = info
                .szName
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(info.szName.len());
            let raw_name = String::from_utf16_lossy(&info.szName[..end]);
            let addr = unsafe { info.Address.Anonymous.ullLong };
            let is_airpods =
                known_aap_addrs.contains(&addr) || raw_name.to_lowercase().contains("airpod");

            if is_airpods {
                let connected = info.fConnected.as_bool();
                let dev = ConnectedAirPodsDevice {
                    bt_address: addr,
                    name: clean_airpods_display_name(&raw_name),
                    raw_name,
                    connected,
                };
                if connected {
                    connected_match = Some(dev);
                    break;
                } else if fallback.is_none() {
                    fallback = Some(dev);
                }
            }
            if unsafe { BluetoothFindNextDevice(handle, &mut info) }.is_err() {
                break;
            }
        }
        let _ = unsafe { BluetoothFindDeviceClose(handle) };
        connected_match.or(fallback)
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Kiểm tra và xác thực dịch vụ Apple AAP Server (L2CAP PSM 0x1001) trực tiếp qua Windows Bluetooth Radio SDP
pub struct LotusAirDriverBridge {
    #[cfg(windows)]
    handle: Option<windows::Win32::Foundation::HANDLE>,
    #[cfg(windows)]
    ntpods: Option<ntpods::Transport>,
    remote_address: Option<u64>,
    is_connected: bool,
}

unsafe impl Send for LotusAirDriverBridge {}
unsafe impl Sync for LotusAirDriverBridge {}

impl LotusAirDriverBridge {
    pub fn new() -> Self {
        Self {
            #[cfg(windows)]
            handle: None,
            #[cfg(windows)]
            ntpods: None,
            remote_address: None,
            is_connected: false,
        }
    }

    /// Open the real kernel transport. SDP discovery alone is not an AAP transport.
    pub fn open(&mut self) -> Result<()> {
        #[cfg(windows)]
        if self.handle.is_some() || self.ntpods.is_some() {
            return Ok(());
        }
        #[cfg(windows)]
        {
            if let Ok(transport) = ntpods::Transport::open() {
                self.ntpods = Some(transport);
                info!("Using NTPodsAAP KMDF transport");
                return Ok(());
            }
            use windows::Win32::Foundation::INVALID_HANDLE_VALUE;
            use windows::Win32::Storage::FileSystem::{
                CreateFileW, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_NONE, OPEN_EXISTING,
            };
            use windows::core::PCWSTR;

            let device_path: Vec<u16> = r"\\.\LotusAirL2CAP"
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();

            let try_open = || unsafe {
                CreateFileW(
                    PCWSTR(device_path.as_ptr()),
                    FILE_GENERIC_READ.0 | FILE_GENERIC_WRITE.0,
                    FILE_SHARE_NONE,
                    None,
                    OPEN_EXISTING,
                    Default::default(),
                    None,
                )
            };

            if let Ok(h) = try_open() {
                if h != INVALID_HANDLE_VALUE {
                    info!("Đã kết nối thành công tới LotusAir KMDF/WDM Kernel Driver!");
                    self.handle = Some(h);
                    return Ok(());
                }
            }

            Err(DriverError::DeviceOpenFailed(
                "Không mở được LotusAirL2CAP. Driver phải được Windows nạp; lỗi chữ ký 577 cần xử lý trong cài đặt driver. Chế độ nghe chưa khả dụng.".into()
            ))
        }

        #[cfg(not(windows))]
        {
            Err(DriverError::DriverNotFound)
        }
    }

    /// Gửi yêu cầu mở kênh L2CAP tới AirPods với PSM 0x1001
    pub fn connect_l2cap(&mut self, bt_address: u64, psm: u16) -> Result<()> {
        #[cfg(windows)]
        {
            use windows::Win32::System::IO::DeviceIoControl;
            if let Some(transport) = self.ntpods.as_ref() {
                transport.connect(bt_address, psm)?;
                self.is_connected = true;
                self.remote_address = Some(bt_address);
                return Ok(());
            }
            if let Some(handle) = self.handle {
                let target_addr = if bt_address != 0 && bt_address != 0x1234567890AB {
                    bt_address
                } else if let Some(dev) = find_connected_airpods().filter(|d| d.connected) {
                    dev.bt_address
                } else {
                    bt_address
                };

                let mut target_device_path = [0u16; 260];
                if let Some(nt_path) = find_bth_device_interface_path(target_addr) {
                    info!("KMDF/WDM Driver: Sử dụng BTHENUM PDO path: {}", nt_path);
                    for (i, ch) in nt_path.encode_utf16().take(259).enumerate() {
                        target_device_path[i] = ch;
                    }
                }

                info!(
                    "KMDF/WDM Driver: Mở kết nối L2CAP tới 0x{:012X} trên PSM 0x{:04X}",
                    target_addr, psm
                );
                let req = ConnectL2capRequest {
                    bt_address: target_addr,
                    psm,
                    target_device_path,
                };
                let mut bytes_returned = 0u32;
                let success = unsafe {
                    DeviceIoControl(
                        handle,
                        IOCTL_LOTUSAIR_CONNECT,
                        Some(&req as *const _ as *const _),
                        std::mem::size_of::<ConnectL2capRequest>() as u32,
                        None,
                        0,
                        Some(&mut bytes_returned),
                        None,
                    )
                };

                if success.is_ok() {
                    self.is_connected = true;
                    self.remote_address = Some(target_addr);
                    return Ok(());
                } else {
                    return Err(DriverError::IoctlFailed(format!(
                        "IOCTL_LOTUSAIR_CONNECT: {}",
                        success.unwrap_err()
                    )));
                }
            }

            Err(DriverError::DriverNotFound)
        }

        #[cfg(not(windows))]
        {
            let _ = (bt_address, psm);
            Err(DriverError::DriverNotFound)
        }
    }

    /// Send an AAP packet through the loaded kernel driver.
    pub fn send_packet(&self, data: &[u8]) -> Result<()> {
        #[cfg(windows)]
        {
            use windows::Win32::System::IO::DeviceIoControl;
            if let Some(transport) = self.ntpods.as_ref() {
                return transport.send(data);
            }
            if let Some(handle) = self.handle {
                let mut bytes_returned = 0u32;
                let success = unsafe {
                    DeviceIoControl(
                        handle,
                        IOCTL_LOTUSAIR_SEND,
                        Some(data.as_ptr() as *const _),
                        data.len() as u32,
                        None,
                        0,
                        Some(&mut bytes_returned),
                        None,
                    )
                };
                if success.is_ok() {
                    return Ok(());
                } else {
                    return Err(DriverError::IoctlFailed(format!(
                        "IOCTL_LOTUSAIR_SEND: {}",
                        success.unwrap_err()
                    )));
                }
            }

            Err(DriverError::DriverNotFound)
        }

        #[cfg(not(windows))]
        {
            let _ = data;
            Err(DriverError::DriverNotFound)
        }
    }

    /// Receive an AAP packet from the loaded kernel driver.
    pub fn receive_packet(&self) -> Result<Vec<u8>> {
        #[cfg(windows)]
        {
            use windows::Win32::System::IO::DeviceIoControl;
            if let Some(transport) = self.ntpods.as_ref() {
                return transport.receive();
            }
            if let Some(handle) = self.handle {
                let mut buffer = vec![0u8; 1024];
                let mut bytes_returned = 0u32;
                let success = unsafe {
                    DeviceIoControl(
                        handle,
                        IOCTL_LOTUSAIR_RECV,
                        None,
                        0,
                        Some(buffer.as_mut_ptr() as *mut _),
                        buffer.len() as u32,
                        Some(&mut bytes_returned),
                        None,
                    )
                };
                if success.is_ok() && bytes_returned > 0 {
                    buffer.truncate(bytes_returned as usize);
                    return Ok(buffer);
                } else {
                    return Ok(vec![]);
                }
            }

            Err(DriverError::DriverNotFound)
        }

        #[cfg(not(windows))]
        {
            Ok(vec![])
        }
    }

    pub fn disconnect(&mut self) -> Result<()> {
        self.is_connected = false;
        self.remote_address = None;
        #[cfg(windows)]
        {
            self.ntpods.take();
            use windows::Win32::Foundation::CloseHandle;
            if let Some(handle) = self.handle.take() {
                let mut returned = 0;
                unsafe {
                    let _ = windows::Win32::System::IO::DeviceIoControl(
                        handle,
                        IOCTL_LOTUSAIR_DISCONNECT,
                        None,
                        0,
                        None,
                        0,
                        Some(&mut returned),
                        None,
                    );
                    let _ = CloseHandle(handle);
                }
            }
        }
        Ok(())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    #[ignore = "Requires physical AirPods and loaded driver"]
    fn test_connected_airpods_and_aap_bridge() {
        let dev = find_connected_airpods().expect("Tìm thấy AirPods trên Windows");
        println!(
            "Found AirPods: name='{}' (raw='{}'), addr=0x{:012X}, connected={}",
            dev.name, dev.raw_name, dev.bt_address, dev.connected
        );
        assert!(dev.connected, "AirPods phải đang kết nối với Windows");

        let mut bridge = LotusAirDriverBridge::new();
        bridge.open().expect("Mở LotusAirDriverBridge");
        bridge
            .connect_l2cap(dev.bt_address, 0x1001)
            .expect("Kết nối AAP Server PSM 0x1001");

        // Gửi gói bắt tay AAP Handshake chuẩn Apple (16 bytes)
        let handshake = [
            0x00, 0x00, 0x04, 0x00, 0x01, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00,
        ];
        bridge.send_packet(&handshake).expect("Gửi AAP Handshake");
        let ack = bridge.receive_packet().expect("Nhận AAP Handshake ACK");
        assert_eq!(&ack[0..4], &[0x01, 0x00, 0x04, 0x00]);
        println!("AAP Handshake ACK thành công: {:02X?}", ack);
    }
}
