//! Adapter for the documented NTPodsAAP KMDF IOCTL contract.
//! https://github.com/arctumn/ntpods/blob/main/windows/drivers/aap/NTPodsAAP.h
use crate::{DriverError, Result};
use windows::{
    Win32::{
        Devices::DeviceAndDriverInstallation::*,
        Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE},
        Storage::FileSystem::{
            CreateFileW, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_READ, FILE_SHARE_WRITE,
            OPEN_EXISTING,
        },
        System::IO::DeviceIoControl,
    },
    core::{GUID, PCWSTR},
};

const INTERFACE: GUID = GUID::from_u128(0xc0ffee00_1337_4a5b_9e6f_a1b2c3d4e5f6);
const CONNECT: u32 = 0x80002000;
const DISCONNECT: u32 = 0x80002004;
const SEND: u32 = 0x80002008;
const RECEIVE: u32 = 0x8000200c;

pub struct Transport(HANDLE);
unsafe impl Send for Transport {}
unsafe impl Sync for Transport {}

impl Transport {
    pub fn open() -> Result<Self> {
        unsafe {
            let devices = SetupDiGetClassDevsW(
                Some(&INTERFACE),
                PCWSTR::null(),
                None,
                DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
            )
            .map_err(|e| DriverError::DeviceOpenFailed(e.to_string()))?;
            struct DeviceList(HDEVINFO);
            impl Drop for DeviceList {
                fn drop(&mut self) {
                    unsafe {
                        let _ = SetupDiDestroyDeviceInfoList(self.0);
                    }
                }
            }
            let _list = DeviceList(devices);
            let mut interface = SP_DEVICE_INTERFACE_DATA::default();
            interface.cbSize = std::mem::size_of_val(&interface) as u32;
            SetupDiEnumDeviceInterfaces(devices, None, &INTERFACE, 0, &mut interface)
                .map_err(|e| DriverError::DeviceOpenFailed(format!("NTPodsAAP interface: {e}")))?;
            let mut required = 0;
            let _ = SetupDiGetDeviceInterfaceDetailW(
                devices,
                &interface,
                None,
                0,
                Some(&mut required),
                None,
            );
            if required < 8 || required > 65536 {
                return Err(DriverError::DriverNotFound);
            }
            let mut storage = vec![0u64; (required as usize + 7) / 8];
            let detail = storage.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
            (*detail).cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            SetupDiGetDeviceInterfaceDetailW(
                devices,
                &interface,
                Some(detail),
                required,
                None,
                None,
            )
            .map_err(|e| DriverError::DeviceOpenFailed(e.to_string()))?;
            let handle = CreateFileW(
                PCWSTR((*detail).DevicePath.as_ptr()),
                FILE_GENERIC_READ.0 | FILE_GENERIC_WRITE.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                Default::default(),
                None,
            )
            .map_err(|e| DriverError::DeviceOpenFailed(format!("NTPodsAAP: {e}")))?;
            if handle == INVALID_HANDLE_VALUE {
                return Err(DriverError::DriverNotFound);
            }
            Ok(Self(handle))
        }
    }

    fn ioctl(&self, code: u32, input: &[u8], output: &mut [u8]) -> Result<usize> {
        let mut count = 0;
        unsafe {
            DeviceIoControl(
                self.0,
                code,
                (!input.is_empty()).then_some(input.as_ptr() as *const _),
                input.len() as u32,
                (!output.is_empty()).then_some(output.as_mut_ptr() as *mut _),
                output.len() as u32,
                Some(&mut count),
                None,
            )
        }
        .map_err(|e| DriverError::NativeIoctl {
            operation: code,
            hresult: e.code().0 as u32,
            message: e.to_string(),
        })?;
        Ok(count as usize)
    }

    pub fn connect(&self, address: u64, psm: u16) -> Result<()> {
        let mut input = [0u8; 10];
        input[..8].copy_from_slice(&address.to_le_bytes());
        input[8..].copy_from_slice(&psm.to_le_bytes());
        let mut output = [0u8; 8];
        let size = self.ioctl(CONNECT, &input, &mut output)?;
        if size < 8 || u32::from_le_bytes(output[..4].try_into().unwrap()) == 0 {
            return Err(DriverError::IoctlFailed(format!(
                "NTPodsAAP connect status 0x{:08x}",
                u32::from_le_bytes(output[4..].try_into().unwrap())
            )));
        }
        Ok(())
    }
    pub fn send(&self, packet: &[u8]) -> Result<()> {
        self.ioctl(SEND, packet, &mut [])?;
        Ok(())
    }
    pub fn receive(&self) -> Result<Vec<u8>> {
        let mut output = vec![0u8; 4096];
        let size = match self.ioctl(RECEIVE, &40u32.to_le_bytes(), &mut output) {
            Ok(size) => size,
            Err(DriverError::NativeIoctl {
                hresult: 0x80070079 | 0x800705b4,
                ..
            }) => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        output.truncate(size);
        Ok(output)
    }
    pub fn disconnect(&self) {
        let _ = self.ioctl(DISCONNECT, &[], &mut []);
    }
}
impl Drop for Transport {
    fn drop(&mut self) {
        self.disconnect();
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}
