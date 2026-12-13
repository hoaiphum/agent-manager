# Agent Manager

Agent Manager là ứng dụng Windows x64 viết bằng Rust để xem hạn mức Codex 5 giờ và 7 ngày, theo dõi thời điểm đặt lại và chuyển giữa các tài khoản đã lưu.

## Mở ứng dụng

Mở [AgentManager.exe](native/dist/AgentManager.exe). Bản Windows chạy trực tiếp, không cần Python hay trình duyệt.

## Sử dụng hằng ngày

- **Xem hạn mức:** thẻ trên cùng hiển thị tài khoản đang dùng. Chọn **Làm mới** hoặc nhấn `F5` để cập nhật. `N/A` nghĩa là chưa có dữ liệu, không phải hết quota.
- **Thêm tài khoản:** chọn **Thêm tài khoản**, rồi đăng nhập tài khoản mới trong Codex. Agent Manager tự lưu phiên mới.
- **Chuyển tài khoản:** lưu công việc, thoát Codex, chọn tài khoản và bấm **Chuyển tài khoản**, rồi mở lại Codex.
- **Khởi động cùng Windows:** bật trong **Cài đặt → Khởi động cùng Windows**. Khi đăng nhập Windows, app chỉ hiện trong khay hệ thống.
- **Chế độ tối:** bật hoặc tắt trong **Cài đặt → Chế độ tối**. App nhớ lựa chọn của bạn.
- **Tùy chọn reset:** mở trang Usage của ChatGPT để xem lựa chọn của tài khoản. Agent Manager không tự reset hay mua lượt.

Xem [hướng dẫn build và lưu phiên](native/README.md) nếu bạn muốn biên dịch hoặc cần biết dữ liệu được lưu ở đâu.

## Bản web cũ

```powershell
python -m pip install -r requirements.txt
python codex_manager.py
```

Mở [localhost:8765](http://127.0.0.1:8765). Bản web lưu phiên dưới dạng JSON chưa mã hóa.
