# Tra cứu, đọc thành tiếng, tải sách, in EPUB

## Mục đích

Làm nốt những việc Foliate có mà Readbok còn thiếu, giữ app nhẹ và không tự ra mạng.

## Cách làm đã chọn

- Tra từ điển, Wikipedia, dịch: mở trang tra cứu trong trình duyệt của người đọc. Chỉ
  khi bấm thì đoạn đang chọn (tối đa 1000 ký tự) mới được gửi đi. App vẫn chặn mạng,
  không cần khóa API. Cách khác (gọi API trong app) cần mạng và khóa, nên không chọn.
- Kho sách: nút "Tải sách" ở màn hình thư viện mở Project Gutenberg, Standard Ebooks,
  Wikisource tiếng Việt trong trình duyệt. App không tải file.
- Đọc thành tiếng: `spd-say` có sẵn trên máy, chạy offline. Đọc từ trang đang mở, hết
  trang thì tự lật; dừng ở cuối sách, khi đóng/đổi sách, hoặc khi bấm lại. Không có
  `spd-say` thì ẩn nút.
- In EPUB: chỉ in chữ của chương đang đọc (hộp in của GTK). In PDF giữ như cũ.

## Không làm

Giọng đọc riêng, chỉnh tốc độ đọc, từ điển offline, in cả cuốn EPUB hoặc in kèm ảnh.
