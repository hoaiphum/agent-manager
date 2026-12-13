# Agent Manager

## Graphify

- Khi có graphify-out/graph.json, dùng Graphify query/path/explain để định hướng trước khi tìm hoặc đọc mã cho câu hỏi về kiến trúc. Sau đó kiểm tra chi tiết cần thiết trong mã nguồn.
- Sau khi sửa mã, chạy graphify update . để cập nhật đồ thị. Khi cần dựng lại từ đầu, chạy graphify extract . --code-only rồi graphify cluster-only . --no-label.
- Chỉ lập đồ thị mã nguồn cục bộ; không đưa dữ liệu phiên Codex, kho tài khoản, cache hoặc tệp build vào đồ thị. Xem .graphifyignore.
