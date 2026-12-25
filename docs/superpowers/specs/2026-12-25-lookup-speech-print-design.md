# Tra cứu, tải sách, in EPUB

## Mục đích

Làm nốt những việc Foliate có mà Readbok còn thiếu, giữ app nhẹ và chỉ ra mạng khi người đọc bấm.

## Cách làm đã chọn

- Tra từ điển, Wikipedia: mở trang tra cứu trong trình duyệt của người đọc.
- Dịch: ngay trong app, gọi MyMemory (người dùng chọn: miễn phí, không cần khóa; Azure
  dịch tốt hơn nhưng đăng ký cần thẻ). Chỉ khi bấm "Dịch" đoạn đang chọn mới được gửi đi,
  tối đa 2000 ký tự, cắt theo câu thành phần 500 byte. Tiếng nguồn theo sách, không rõ
  thì tiếng Anh, đổi được trong bảng. Không gửi email. Lỗi hay hết lượt thì báo trong
  bảng, có nút mở Google Dịch. Trang sách trong WebKit vẫn bị chặn mạng.
- Kho sách: nút "Tải sách" ở màn hình thư viện mở Project Gutenberg, Standard Ebooks,
  Wikisource tiếng Việt trong trình duyệt. App không tải file.
- In EPUB: chỉ in chữ của chương đang đọc (hộp in của GTK). In PDF giữ như cũ.

## Không làm

Đọc thành tiếng (đã làm rồi gỡ theo yêu cầu, 2026-12-25), từ điển offline, in cả cuốn EPUB hoặc in kèm ảnh.
