# Các mục còn lại

Người dùng yêu cầu làm hết trong một lần; các lựa chọn dưới đây do người thực hiện quyết theo hướng an toàn.

| Mục | Cách làm | Giới hạn |
|---|---|---|
| In cả cuốn EPUB | Nút thứ hai trong "Thông tin sách" | Chỉ chữ, không hình; Ctrl+P vẫn in chương |
| MOBI/AZW3, FB2, FBZ, CBZ | Bộ đọc của foliate-js; nhận dạng theo nội dung | Không CBR; file có DRM bị từ chối |
| Ghi chú vào PDF | Lưu **bản sao** có chú thích chuẩn PDF | File gốc không bao giờ bị sửa |
| Đồng bộ | Thư mục do người dùng chọn, mỗi sách một file JSON; lần sửa hay xóa mới hơn thắng | Dựa vào đồng hồ hai máy; không đồng bộ file sách, cài đặt; chỗ đọc chỉ nhảy theo lúc mở sách |
| PDF hai trang, cuộn | `pdf_layout.rs` xếp trang lên một khung vẽ | Bôi đen chỉ trong một trang |
| Flatpak | `data/io.github.readbok.Readbok.yml` | Chưa build thử |

Chưa làm: đo tốc độ so với Foliate (chạy Foliate sẽ thêm sách mẫu vào thư viện của người dùng, cần hỏi trước).
