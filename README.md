# <img src="data/icons/io.github.ridbuk.Ridbuk.svg" width="128" alt=""> Ridbuk

App đọc EPUB, PDF, MOBI/AZW3, FB2 và CBZ trên Linux, chỉnh được màu giấy vàng và kiểu chữ.

<p align="center"><img src="docs/screenshots/hero.png" alt="Ridbuk đang mở sách trên giấy vàng, có mục lục bên trái"></p>

## Screenshots

![Chế độ tối](docs/screenshots/dark.png)

![Thư viện sách](docs/screenshots/library.png)

![Bảng "Aa" chỉnh màu giấy](docs/screenshots/panel.png)

![Thanh bên liệt kê ghi chú](docs/screenshots/notes.png)

## Cài đặt

```bash
sudo apt install libgtk-4-dev libadwaita-1-dev libwebkitgtk-6.0-dev libpoppler-glib-dev
./install.sh
```

`install.sh` cài vào `~/.local`, không đổi app mở mặc định.

## Dùng

- Mở sách: nút "Mở sách", kéo thả file, hoặc "Mở bằng" trong trình quản lý file.
- Lật trang: ← → PageUp PageDown, nút ‹ ›, thanh kéo, lăn chuột. PDF: cuộn tới mép trang rồi lăn tiếp thì sang trang. "Aa" → Trang (PDF) có "Cách đọc": một trang, hai trang, hoặc cuộn liên tục.
- F11 toàn màn hình, Esc để thoát.
- "Aa": màu giấy, độ vàng, độ sáng, màu tự chọn, theme riêng, kiểu chữ (EPUB), thu phóng (PDF).
- Tìm trong sách: nút kính lúp hoặc Ctrl+F. Gõ đúng dấu; hoa thường như nhau.
- Thanh trên và dưới tự ẩn khi đọc, rê chuột sát mép thì hiện. Tắt ở "Aa" → Trang.
- Thanh tiến độ có vạch chia phần; nhảy đi đâu cũng có nút quay lại. ⓘ xem thông tin sách.
- "Aa" → Trang (EPUB): "Cách đọc" (một trang, hai trang, cuộn), ngắt từ, bề rộng cột. Cửa sổ dọc thì "Hai trang" cũng chỉ hiện một.
- Thư viện có ô tìm theo tên sách, tác giả (gõ không dấu cũng ra).
- Ghi chú: nút ⋮ ở tab Ghi chú để xuất Markdown/JSON hoặc nhập lại; PDF còn lưu được một bản sao có sẵn đánh dấu và ghi chú (file gốc giữ nguyên). "Trích dẫn" chép kèm nguồn.
- Ctrl +/-/0 phóng to, thu nhỏ, về mặc định. "Aa" → Trang có "Đảo màu ảnh ở nền tối" (EPUB).
- In: Ctrl+P hoặc ⓘ → In… (PDF in cả sách; EPUB in chữ của chương đang đọc, ⓘ có thêm "In cả cuốn…").
- Bôi đen chữ → ⋮: tra từ điển, Wikipedia, dịch sang tiếng Việt. Từ điển và Wikipedia mở trong trình duyệt của bạn.
- Dịch ngay trong app bằng [MyMemory](https://mymemory.translated.net): không cần khóa, khoảng 5000 ký tự mỗi ngày, mỗi lần tối đa 2000. Đoạn bôi đen được gửi tới máy chủ của họ khi bạn bấm "Dịch", nên đừng dịch nội dung riêng tư. Có nút mở Google Dịch nếu muốn.
- "Đồng bộ" ở màn hình thư viện: chọn một thư mục có ở cả hai máy (Drive, Syncthing, USB). Ghi chú, chỗ đang đọc, đánh dấu trang được gộp khi mở và khi đọc; sách nhận ra theo nội dung file. Không đồng bộ file sách hay cài đặt.
- "Tải sách" ở màn hình thư viện mở Project Gutenberg, Standard Ebooks, Wikisource trong trình duyệt.
- Đánh dấu và ghi chú: bôi đen chữ, bấm nút bút. Chọn màu hoặc kiểu gạch, gõ ghi chú (tự lưu). Bấm lại đoạn đã đánh dấu để sửa hay xóa.
- Thanh bên có ba tab: Mục lục, Ghi chú (lọc được), Đánh dấu. Nó nằm cạnh trang và chỉ đóng khi bấm lại nút mục lục.
- Ghi chú lưu ở `~/.local/share/ridbuk/notes/`, đi theo nội dung file: đổi tên hay chuyển chỗ sách vẫn còn. PDF bản scan không bôi đen được.

## Flatpak

`data/io.github.ridbuk.Ridbuk.yml` là cấu hình Flatpak, **chưa build thử**; lệnh build nằm ở đầu file.

## Hiệu năng đã đo (2026-12-24)

Bản release, sách mẫu nhỏ, **màn hình ảo Xvfb, vẽ bằng CPU**, máy 20 nhân. Số trên màn hình thật sẽ khác.

| Việc | Kết quả | Mục tiêu |
|---|---|---|
| Mở đến thư viện (3 lần) | 0,33–0,59 s | < 1 s |
| Mở thẳng một PDF / EPUB | 0,36 s / 0,59 s | |
| Lật trang PDF (trung vị, 4 lần) | 17 ms | < 100 ms |
| Lật trang EPUB (trung vị, 9 lần) | 29 ms | < 100 ms |
| Bộ nhớ (PSS, cả tiến trình con) thư viện / PDF / EPUB | 72 / 114 / 248 MB | |

Chưa so sánh hiệu năng với Foliate.

## Phát triển

```bash
cargo test
node --test tests/js/*.test.mjs
cargo run --example make_samples   # tạo samples/sample.pdf và sample.epub
```

## Giấy phép

Mã của Ridbuk theo giấy phép MIT, xem [LICENSE](LICENSE). Mã bên thứ ba giữ giấy phép riêng, xem [assets/reader/vendor/README.md](assets/reader/vendor/README.md). Ridbuk liên kết với Poppler (GPL), nên bản đã build nếu đem phân phối phải theo GPL.
