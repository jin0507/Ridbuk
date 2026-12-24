# Readbok: app đọc EPUB và PDF trên Linux

Ngày: 2026-12-24. Trạng thái: chờ duyệt.

Các mục đánh dấu **(đề xuất)** là do người viết thiết kế tự điền, có thể sửa.

## Mục đích

Giữ sự đơn giản, dễ dùng của Foliate, nhưng cho chỉnh được nhiều hơn, trước hết là màu giấy vàng.

## Yêu cầu đã chốt

- Viết bằng Rust.
- Đọc EPUB và PDF.
- Chỉnh được màu vàng cho dễ đọc.
- Chạy tốt, nhẹ, nhanh trên Linux. Không cần hệ điều hành khác.

## Màn hình

```
Thư viện                              Đọc sách
┌──────────────────────────────┐      ┌──────────────────────────────┐
│ [+ Mở sách]        Readbok   │      │ ‹ ☰ Mục lục   Tên sách  🔖 Aa│
│ ┌────┐  ┌────┐  ┌────┐       │      │                              │
│ │bìa │  │bìa │  │bìa │       │      │     nội dung trang sách      │
│ └────┘  └────┘  └────┘       │      │                              │
│  35%     80%     2%          │      │ ‹        ──●────── 35%     › │
└──────────────────────────────┘      └──────────────────────────────┘

Bảng "Aa"
┌────────────────────────────────┐
│ Giấy: (Trắng)(Vàng)(Sepia)(Tối)│
│ Độ vàng     ──────●───         │
│ Độ sáng     ────────●─         │
│ Màu nền [■]     Màu chữ [■]    │
│ [Lưu thành theme riêng]        │
│ ─────────── chỉ EPUB ───────── │
│ Font [▾]  Cỡ chữ  [-] 18 [+]   │
│ Giãn dòng ──●──  Lề ──●──      │
│ Căn đều [x]   Số cột [1|2]     │
│ ─────────── chỉ PDF ────────── │
│ Thu phóng: (Vừa rộng)(Vừa trang)│
│ Giữ màu gốc [ ]                │
└────────────────────────────────┘
```

## Phạm vi bản đầu (đề xuất)

Có:

- Thư viện gồm các sách đã mở, có bìa và phần trăm đã đọc.
- Mở sách bằng nút, kéo thả, hoặc mở file từ trình quản lý file.
- Nhớ vị trí đang đọc của từng cuốn.
- Mục lục, đánh dấu trang, lật trang bằng phím mũi tên, chuột và thanh kéo, toàn màn hình.
- Toàn bộ tùy chỉnh trong bảng "Aa". Thay đổi thấy ngay, được lưu lại, áp dụng cho mọi sách.

Chưa làm: tìm trong sách, tô sáng và ghi chú, từ điển, đọc thành tiếng, đồng bộ, các định dạng khác (MOBI, FB2, CBZ), Flatpak/Snap.

Không được để xảy ra: màn đọc rối vì nhiều nút; app chậm hoặc ngốn máy rõ rệt hơn Foliate.

## Quy tắc màu

- "Độ vàng" đi từ trắng đến vàng đậm. "Độ sáng" làm dịu hoặc sáng nền. Chọn màu nền bằng tay thì ghi đè hai thanh này.
- Màu áp dụng cho cả trang sách lẫn thanh công cụ.
- EPUB: thay màu nền và màu chữ của sách bằng màu theme.
- PDF, nền sáng: nhân (multiply) màu giấy lên trang đã dựng, nên trắng thành vàng, chữ đen giữ nguyên.
- PDF, nền tối: đảo độ sáng của trang.
- "Giữ màu gốc" tắt việc đổi màu trang PDF, dành cho sách nhiều ảnh.

## Các cách đã cân nhắc

| Cách | Được | Mất |
|---|---|---|
| **A. GTK4 + libadwaita, trang sách dùng WebKit** (đã chọn) | Giống Foliate, hợp GNOME, EPUB hiển thị tốt | Có một phần JavaScript, chỉ chạy trên Linux |
| B. Tauri | Làm giao diện nhanh, đa nền tảng | Phần lớn giao diện không phải Rust |
| C. Thuần Rust (egui/iced, tự dàn trang) | Gần 100% Rust, nhẹ nhất | Tự dàn trang EPUB rất tốn công, dễ xấu |

Chọn A vì hợp yêu cầu chỉ chạy trên Linux, và công sức dồn vào phần tùy chỉnh.

Một điểm đổi so với lúc trình bày: **PDF dùng Poppler thay cho PDF.js**, vì dựng trang bằng thư viện gốc nhanh và ít tốn bộ nhớ hơn. WebKit chỉ dùng cho EPUB.

Giới hạn cần biết: phần EPUB dùng WebKit giống Foliate, nên khi đọc EPUB app sẽ không nhẹ hơn Foliate nhiều. Lợi thế rõ hơn nằm ở PDF.

## Cấu trúc

| Phần | Làm gì | Công nghệ |
|---|---|---|
| Vỏ app | Cửa sổ, thư viện, mục lục, bảng "Aa" | gtk4-rs, libadwaita |
| Trình đọc EPUB | Phân trang, mục lục, vị trí (CFI), áp kiểu chữ và màu | webkit6 + foliate-js (MIT, đóng gói kèm app) |
| Trình đọc PDF | Dựng trang, mục lục, thu phóng, đổi màu | poppler-rs, cairo |
| Theme | Tính màu từ các thanh chỉnh, sinh CSS cho EPUB và phép hòa màu cho PDF | Rust thuần, không phụ thuộc giao diện |
| Lưu trữ | Cài đặt, theme riêng, thư viện, vị trí đọc, đánh dấu trang | File JSON trong `~/.config/readbok` và `~/.local/share/readbok` |

Hai trình đọc cùng một giao diện chung: mở sách, trang trước/sau, đi đến vị trí, lấy mục lục, áp theme. Vỏ app không cần biết đang đọc loại nào.

## An toàn và lỗi

- Nội dung EPUB là HTML không tin cậy: chặn script trong sách và chặn truy cập mạng.
- File hỏng, có mật khẩu (PDF) hoặc có DRM: báo lỗi rõ ràng, không thoát app. PDF có mật khẩu thì hỏi mật khẩu; DRM không hỗ trợ.
- File sách bị xóa hay chuyển chỗ: thư viện báo không tìm thấy và cho gỡ khỏi danh sách.
- File cài đặt hỏng: đổi tên để giữ lại, dùng mặc định.

## Hiệu năng (mục tiêu đề xuất)

- Mở app đến khi thấy thư viện: dưới 1 giây.
- Lật trang: dưới 100 ms.
- PDF chỉ dựng trang đang xem và trang kề, dựng ngoài luồng giao diện.

## Kiểm thử

- Test tự động cho phần theme, lưu trữ và đổi màu PDF.
- Vài file EPUB và PDF mẫu để kiểm tra mở sách, mục lục, vị trí đọc.
- Giao diện kiểm tra bằng tay.

## Môi trường

Ubuntu 26.04, GNOME. Đã có Rust. Cần cài thêm:

```bash
sudo apt install libgtk-4-dev libadwaita-1-dev libwebkitgtk-6.0-dev libpoppler-glib-dev
```

Cài đặt app: build bằng `cargo`, kèm file `.desktop` để mở EPUB/PDF từ trình quản lý file.

## Để người làm tự quyết

Phiên bản crate, chia module chi tiết, giá trị màu của các theme có sẵn, phím tắt.
