# Readbok: tô sáng và ghi chú

Ngày: 2026-12-24. Bổ sung cho [thiết kế bản đầu](2026-12-24-readbok-design.md). Các mục **(đề xuất)** do người viết tự điền, có thể sửa.

## Mục đích

Đánh dấu và ghi lại suy nghĩ ngay trên đoạn đang đọc, mà màn đọc vẫn gọn.

## Đã chốt

- Bôi đen chữ thì hiện menu nhỏ: sao chép, hoặc bút để đánh dấu.
- Bảng sửa đoạn đánh dấu và tab "Ghi chú" làm theo Foliate (ảnh người dùng gửi).
- Bấm vào đoạn đã tô để sửa ghi chú hoặc xóa.
- Thanh bên có tab "Ghi chú", bấm một mục thì nhảy đến đoạn đó.
- Ba tab như Foliate, theo thứ tự Mục lục, Ghi chú, Đánh dấu, mỗi tab có biểu tượng kèm chữ.
- Ghi chú lưu trong dữ liệu của app, không sửa file sách.
- Làm cả EPUB và PDF, EPUB trước.

## Màn hình

```
Bôi đen chữ                 Sau khi bấm bút, hoặc bấm đoạn đã đánh dấu
┌───────────────┐           ┌────────────────────────────┐
│  ⧉ Chép   ✎   │           │ [● Vàng        ▾]  🗑   ⋮  │
└───────────────┘           ├────────────────────────────┤
                            │ Ghi chú của bạn…           │
                            └────────────────────────────┘

Thanh bên, tab "Ghi chú"
┌──────────────────────────────┐
│ ▾ Chương 1                   │
│ ┌──────────────────────────┐ │
│ │ ●  trôi đi thật chậm     │ │
│ │ ──────────────────────── │ │
│ │ Ý này hay, đọc lại.      │ │
│ │ 24/12/2026 21:24      🗑 │ │
│ └──────────────────────────┘ │
│ [🔍 Lọc ghi chú…           ] │
│ Mục lục  Ghi chú  Đánh dấu   │
└──────────────────────────────┘
```

## Quy tắc

- Kiểu đánh dấu, chọn trong một danh sách: tô màu (vàng, cam, đỏ, hồng tím, xanh ngọc, xanh lá, màu tự chọn), gạch chân, gạch lượn sóng, gạch ngang.
- Bấm bút là đánh dấu ngay bằng kiểu dùng lần trước (lần đầu là vàng) và mở bảng sửa.
- Ghi chú gõ ngay trong bảng, tự lưu. Nút ⋮ có "Sao chép đoạn này".
- Tab "Ghi chú" gom theo chương, theo thứ tự trong sách. Ô lọc tìm trong cả đoạn trích lẫn ghi chú, không phân biệt hoa thường.
- Độ đậm của màu tô đủ để thấy trên giấy vàng, nhạt bớt ở theme tối **(đề xuất)**.
- Ghi chú gắn với **nội dung file**, không gắn với đường dẫn: đổi tên, chuyển chỗ, hay gỡ khỏi thư viện rồi mở lại đều không mất.
- PDF bản scan không có lớp chữ: không bôi đen được, app không báo lỗi.

Chưa làm: nhập/xuất ghi chú, ghi ghi chú vào file PDF, đồng bộ.

## Các cách đã cân nhắc (cho PDF)

| Cách | Được | Mất |
|---|---|---|
| **Chọn chữ bằng Poppler trên trang đang vẽ** (đề xuất) | Giữ trình đọc PDF hiện có, vẫn nhanh và nhẹ | Tự làm thao tác kéo chuột và vẽ vùng chọn |
| Chuyển PDF sang PDF.js trong WebKit | Bôi đen có sẵn | Viết lại phần đọc PDF, nặng hơn |
| Kéo khung chữ nhật để tô | Đơn giản nhất, dùng được cả bản scan | Không lấy được chữ để sao chép hay xem lại |

EPUB dùng cơ chế tô sáng có sẵn của foliate-js.

## Dữ liệu và lỗi

- Mỗi cuốn một file `~/.local/share/readbok/notes/<md5 nội dung>.json`.
- File ghi chú hỏng được đổi thành `.bak`, không bị ghi đè.
- Không lưu được thì báo cho người dùng, không chỉ ghi ra log.
