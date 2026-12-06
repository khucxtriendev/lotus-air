# LotusAir — AirPods trên Windows 11

Ứng dụng Rust + Slint, giao diện native, không chạy WebView2, HTML hoặc Node.js.
Bluetooth/BLE/AAP chạy độc lập với giao diện. Cửa sổ và ảnh được tạo khi cần;
đóng giao diện sẽ giải phóng sau 15 giây. Animation chỉ chạy khi popup đang hiện.

## Chức năng

- Đọc pin BLE, hiển thị popup tai nghe/hộp sạc độ nét cao với hiệu ứng nổi mượt 60 fps.
- Chuyển AirPods sang PC qua Windows Bluetooth audio, chọn đầu ra, chỉnh âm lượng và media.
- Chống ồn, xuyên âm, thích ứng và các tùy chọn AirPods qua driver L2CAP thực.
- Cài đặt native, khay hệ thống, tự khởi động không mở console.
- Trạng thái kết nối âm thanh và trạng thái engine điều khiển được hiển thị riêng.
- Chỉ xác nhận đổi chế độ nghe khi nhận phản hồi thật từ tai nghe.

## Build

Windows x64, Rust 1.95 trở lên, MSVC + Windows SDK. Không cần npm.

```powershell
cargo build --release -p lotusair-app
cargo test --workspace
cargo run -p lotusair-app -- --show
```

Nếu ổ dự án ít chỗ, đặt `CARGO_TARGET_DIR` sang một thư mục build trên ổ còn trống.
Sau khi build, cài bản release và thiết lập tự khởi động:

```powershell
.\scripts\install.ps1 -BinaryPath .\target\release\lotusair-app.exe
```

Installer giữ bản exe trước đó trong `%LOCALAPPDATA%\LotusAir\backups`, giữ nguyên
cấu hình thiết bị, chép artwork và đăng ký exe GUI trực tiếp trong Startup.

## Driver điều khiển

Xem chẩn đoán trong Cài đặt hoặc chạy:

```powershell
.\scripts\check-driver.ps1
& "$env:LOCALAPPDATA\LotusAir\LotusAir.exe" --diagnose
```

Driver `LotusAirL2CAP` phải được Windows nạp thì mới điều khiển ANC/AAP được.
Lỗi 577 nghĩa là Windows từ chối chữ ký kernel driver. Chữ ký Authenticode
hợp lệ của chứng chỉ tự ký không đồng nghĩa driver được Windows cho phép nạp.
Cần driver được ký phù hợp, hoặc cấu hình máy thử nghiệm để chấp nhận driver test-signed.
Ứng dụng và installer giao diện không tự thay Secure Boot, Test Mode hay khởi động lại máy.

Đọc pin BLE và thao tác Windows audio không phụ thuộc driver L2CAP. Nếu driver
không chạy, giao diện báo rõ và khóa các thao tác phần cứng thay vì trả kết quả giả.

Log và chẩn đoán: `%LOCALAPPDATA%\LotusAir\lotusair.log`, `diagnostics.txt`.
`--test-takeover` là phép thử phần cứng có đổi đầu ra âm thanh, ghi kết quả vào
`takeover-test.txt`; chỉ chạy khi đã thoát bản app đang hoạt động.

## Artwork và mã nguồn trước đây

Artwork tai nghe và hộp sạc AirPods 4 ANC trong `crates/lotusair-app/assets/` được tạo riêng ở độ phân giải cao với nền trong suốt khử răng cưa.
Thông tin bản quyền và ghi chú: [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md), [LICENSE](LICENSE).
Các tệp `frontend/`, `src-tauri/` và [tài liệu cũ](docs/legacy-tauri.md) được giữ
để tham khảo; chúng không thuộc bản build native hiện tại. Số đo RAM trong tài liệu cũ
không áp dụng cho bản Slint, cần đo lại trên máy thực tế.
