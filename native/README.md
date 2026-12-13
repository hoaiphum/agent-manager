# Agent Manager cho Windows x64

Ứng dụng Rust chạy bằng Win32 và GDI. Không chạy Flask, Python, máy chủ web hay WebView. Bản desktop dùng giao diện sáng màu xanh; chưa có công tắc giao diện tối như bản web. Không nên thao tác chuyển hoặc lưu phiên đồng thời trên hai bản.

## Dùng thử trước

Nháy đúp **dist\Demo.cmd**, hoặc mở PowerShell tại thư mục `native`:

```powershell
.\dist\AgentManager.exe --demo
```

Bốn tài khoản giả chỉ tồn tại trong bộ nhớ. Tìm, lọc, che email, lưu, chuyển, xóa và làm mới đều thử được mà không chạm hồ sơ thật. Chạy lại để khôi phục dữ liệu mẫu. Chế độ này không gọi mạng, không đăng nhập và không mở trình duyệt. Tham số dòng lệnh không nhận diện cũng đi vào bản thử.

## Dùng với phiên thật

Mở **dist\AgentManager.exe** không kèm tham số. Chỉ cần tệp EXE trên Windows 10/11 x64. Không yêu cầu quyền quản trị.

- Ứng dụng tìm phiên ở `%CODEX_HOME%\auth.json`, mặc định `%USERPROFILE%\.codex\auth.json`, và các bản lưu ở `accounts_vault` bên cạnh. Hỗ trợ phiên đăng nhập ChatGPT dạng tệp có địa chỉ email và ID. Không đọc Windows Credential Manager, không hỗ trợ khóa API hoặc hồ sơ chỉ dùng kho khóa hệ thống.
- Khi mở hoặc bấm **Làm mới** (F5), ứng dụng gửi yêu cầu tra hạn mức của từng phiên tới `https://chatgpt.com/backend-api/wham/usage` qua HTTPS WinHTTP. Không nhận chuyển hướng. Đây là endpoint nội bộ có thể thay đổi. Không hiển thị token. Nếu phiên hết hạn, đăng nhập lại trong Codex rồi làm mới. Không tự gia hạn hoặc cộng gộp hạn mức.
- **Ctrl+F** tìm tài khoản; nhấp tiêu đề cột để sắp xếp. **Ctrl+H** che email và ID trên giao diện. Chọn một dòng rồi mở **Chi tiết** để xem giờ đặt lại theo múi giờ máy. Dữ liệu chưa có là N/A, không mặc định là 0%. Khi đến hạn, bấm F5 để xác nhận giá trị mới.
- **Tùy chọn reset** chỉ dẫn tới [Usage](https://chatgpt.com/settings/usage) nếu xác nhận. Kiểm tra đúng tài khoản trong trình duyệt. Không tự reset hoặc mua lượt.
- **Lưu phiên** tạo hoặc cập nhật tệp `.amv` mã hóa bằng Windows DPAPI cho người dùng hiện tại. Không chuyển bản lưu sang máy hoặc tài khoản Windows khác. Phiên gốc do Codex quản lý vẫn là `auth.json`. Bản JSON cũ của web vẫn đọc được và không tự xóa hay mã hóa lại; bản web không đọc tệp `.amv`. Không chia sẻ thư mục hồ sơ.
- **Thêm tài khoản**: chọn nút này trước khi đăng nhập tài khoản mới trong Codex. Agent Manager lưu phiên hiện tại (nếu có), chờ tối đa 3 phút, rồi tự lưu phiên mới bằng DPAPI và cập nhật danh sách. Không cần bấm **Lưu phiên** hay **Làm mới**. **Hủy chờ** dừng việc tìm phiên mới. Không nhập mật khẩu trong Agent Manager.
- **Chuyển tài khoản**: lưu công việc và thoát Codex trước khi xác nhận. Ứng dụng sao lưu phiên hiện tại bằng DPAPI, ghi phiên đã chọn bằng tệp tạm cùng thư mục và thay thế nguyên tử, không buộc đóng hay tự khởi động Codex. Tự mở lại Codex sau thông báo thành công.
- **Xóa bản lưu** xóa các bản sao cùng email và ID (gồm cả JSON cũ) sau khi xác nhận. Không xóa tài khoản OpenAI hoặc tệp `auth.json` đang dùng.

## Khởi động cùng Windows

Mặc định tắt. Trong bản thật, vào **Cài đặt → Khởi động cùng Windows** để bật hoặc tắt cho tài khoản Windows hiện tại; không cần quyền quản trị. Bản demo không thay đổi tùy chọn này. Windows có thể tắt mục này riêng trong **Settings → Apps → Startup**. Nếu di chuyển file EXE, tắt rồi bật lại từ vị trí mới để Windows mở đúng file.

## Build và kiểm tra

Dùng Rust stable cho `x86_64-pc-windows-msvc`, Visual Studio C++ Build Tools và Windows SDK. Trong thư mục `native`, Cargo đọc `.cargo/config.toml` và liên kết tĩnh CRT.

```powershell
cargo fmt --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
cargo build --release --locked
New-Item -ItemType Directory -Force dist | Out-Null
Copy-Item target\release\agent-manager.exe dist\AgentManager.exe
.\dist\AgentManager.exe --demo
```

Bài kiểm tra dùng các tệp giả trong thư mục tạm và mẫu nội bộ; không cần thông tin đăng nhập. Bản dựng local chưa ký số. Không tắt bảo vệ Windows để chạy tệp không rõ nguồn gốc.

