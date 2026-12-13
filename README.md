# Agent Manager

Dashboard local để xem quota Codex 5 giờ và 7 ngày, lưu phiên Codex và chủ động đổi phiên. Không gộp quota, không tự đổi tài khoản và không tác động đến hạn mức của dịch vụ.

## Chạy trên Windows

Trong PowerShell tại thư mục project:

    python -m pip install -r requirements.txt
    python codex_manager.py

Mở http://127.0.0.1:8765 nếu trình duyệt chưa tự mở. Có thể dùng `--no-browser` và `--port 8766` nếu cần.

1. **Lưu phiên hiện tại** nếu bạn muốn giữ nó để dùng lại. Làm mới quota không sao chép phiên vào kho.
2. **Đăng nhập mới** cần Codex CLI. Nếu không có CLI, đăng nhập trong Codex Desktop rồi chọn lưu phiên hiện tại.
3. Trước khi **đổi phiên**, lưu công việc và thoát Codex Desktop. Dashboard không tắt ứng dụng. Mở lại Codex để nạp phiên mới.
4. Xóa bản lưu không đăng xuất khỏi phiên đang dùng.

Dữ liệu quota thiếu hoặc hết hạn đăng nhập được báo riêng, không coi là 0%. Dữ liệu quota lấy từ endpoint mà bản demo đã dùng; nếu endpoint thay đổi, đối chiếu với mục Usage chính thức trong Codex.

## Đặt lại hạn mức Codex

Chọn **Tùy chọn reset** trên thẻ tài khoản đang dùng, rồi mở trang Usage chính thức của ChatGPT. Hãy kiểm tra đúng tài khoản trước khi xác nhận dùng lượt reset được tặng hoặc mua reset nếu có. Agent Manager không kiểm tra quyền reset, không đổi tài khoản trên web, không tiêu lượt và không thanh toán. Nếu web không hiện lựa chọn, kiểm tra **Settings → Usage & billing** trong Codex Desktop. Sau khi thực hiện, quay lại dashboard và chọn **Làm mới**.

## Xem thử với dữ liệu mẫu

    python demo_dashboard.py

Bản demo chạy tại http://127.0.0.1:8766. Không đọc phiên thật, không gọi mạng để đo quota và không mở OAuth. Các bản lưu mẫu chỉ tồn tại trong lần chạy đó.

## Bảo mật và kiểm thử

Dashboard chỉ lắng nghe loopback. Các bản lưu cũ và mới vẫn chứa thông tin phiên **chưa mã hóa** trong thư mục cấu hình Codex. Không chia sẻ hoặc đồng bộ kho bản lưu. Chỉ tạo bản lưu khi thực sự cần. Bản này không tự mở hay gửi thông tin phiên tới nơi nào khác ngoài yêu cầu quota hiện có tới ChatGPT.

    python -B -m unittest -v

Các test dùng dữ liệu giả trong thư mục tạm; không yêu cầu đăng nhập.
