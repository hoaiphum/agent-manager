# Build Agent Manager cho Windows

Bản Windows chạy trực tiếp từ [AgentManager.exe](dist/AgentManager.exe). Xem [README chính](../README.md) để biết cách thêm và chuyển tài khoản.

## Build từ mã nguồn

Cần Rust stable cho `x86_64-pc-windows-msvc`, Visual Studio C++ Build Tools và Windows SDK. Trong PowerShell, tại thư mục `native`:

```powershell
cargo test --locked
cargo build --release --locked
New-Item -ItemType Directory -Force dist | Out-Null
Copy-Item target\release\agent-manager.exe dist\AgentManager.exe
```

Chọn **Thoát** từ biểu tượng Agent Manager ở khay hệ thống trước khi thay file EXE. Nút đóng cửa sổ chỉ ẩn app xuống khay. Không cần đóng Codex nếu bạn chỉ cập nhật ứng dụng.

## Phiên đăng nhập

- Agent Manager đọc phiên Codex dạng tệp từ `%CODEX_HOME%\auth.json`, mặc định là `%USERPROFILE%\.codex\auth.json`. Không hỗ trợ phiên chỉ lưu trong Windows Credential Manager hoặc khóa API.
- Bản lưu mới nằm trong `accounts_vault` cạnh `auth.json` và được Windows DPAPI mã hóa theo tài khoản người dùng. Bản JSON cũ không tự chuyển đổi.
- Nếu phiên hết hạn, đăng nhập lại trong Codex rồi chọn **Làm mới**. Tránh lưu hoặc chuyển phiên đồng thời trên bản web và bản Windows.
