# Highlight & Notes Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Tô sáng và ghi chú trên EPUB và PDF.

**Architecture:** Mô hình và lưu trữ ghi chú là Rust thuần (`src/notes.rs`). Hai trình đọc báo "đã bôi đen" / "đã bấm vào đoạn tô" qua `ReaderEvent` và nhận danh sách cần vẽ; cửa sổ app lo menu, ô ghi chú và thanh bên.

**Tech Stack:** như bản đầu; không thêm crate.

**Spec:** [docs/superpowers/specs/2026-12-24-highlight-notes-design.md](../specs/2026-12-24-highlight-notes-design.md)

## Global Constraints

- Không sửa file sách. Chữ trên giao diện bằng tiếng Việt.
- Giữ nguyên CSP và proxy chặn mạng của trình đọc EPUB.
- Test dùng thư mục tạm, không đụng `~/.config/readbok` hay `~/.local/share/readbok`.

## Review Focus

- Hai file giống hệt nội dung ở hai chỗ: dùng chung ghi chú, lưu ở nơi này không làm mất ở nơi kia (Task 1).
- Ghi chú có xuống dòng, dấu nháy, thẻ `<script>`: hiện đúng nguyên văn, không chạy gì trong trang sách (Task 2).
- Bôi đen ngược từ dưới lên, hoặc kéo ra ngoài trang PDF: ra cùng vùng chọn hoặc bị kẹp về mép (Task 4).
- Bấm chuột không kéo trên trang PDF: không tạo vùng chọn rỗng (Task 4).
- Tô ở cỡ chữ này, mở lại ở cỡ chữ khác: đoạn tô vẫn đúng chữ (Task 3, kiểm tra tay).

---

### Task 1: Mô hình và lưu ghi chú

**Files:** Create `src/notes.rs`; Modify `src/lib.rs`, `src/store.rs`

**Produces:**

```rust
pub enum Mark { Highlight(Rgb), Underline, Squiggly, Strikethrough }        // mặc định Highlight vàng #ffff00
pub struct PdfRect { pub x: f64, pub y: f64, pub width: f64, pub height: f64 }  // điểm PDF, gốc trên-trái
pub enum Anchor { Epub(String), Pdf { page: u32, rects: Vec<PdfRect> } }          // Epub = CFI
pub struct Highlight { pub id: u64, pub anchor: Anchor, pub text: String,
    pub note: Option<String>, pub mark: Mark, pub label: String, pub created_at: u64 }
pub struct Notes { pub items: Vec<Highlight> }
impl Notes {
    pub fn add(&mut self, anchor: Anchor, text: &str, mark: Mark, label: &str, now: u64) -> u64; // id mới, không trùng
    pub fn set_note(&mut self, id: u64, note: &str);      // chuỗi trắng = bỏ ghi chú
    pub fn set_mark(&mut self, id: u64, mark: Mark);
    pub fn filter(&self, query: &str) -> Vec<&Highlight>;  // đoạn trích hoặc ghi chú, không phân biệt hoa thường
    pub fn remove(&mut self, id: u64);
}
pub fn book_id(path: &Path) -> io::Result<String>;        // md5 nội dung, đọc theo khối
impl Store {
    pub fn load_notes(&self, id: &str) -> Notes;
    pub fn save_notes(&self, id: &str, n: &Notes) -> io::Result<()>;   // notes/<id>.json
}
```

- [ ] **Step 1:** Test: `ids_are_unique_after_removal`; `blank_note_clears_it`; `same_content_same_id_after_rename`; `different_content_different_id`; `notes_round_trip_with_quotes_and_newlines`; `filter_matches_quote_or_note_ignoring_case` (có chữ Việt: "TRÔI" khớp "trôi"); `corrupt_notes_are_kept_as_bak`.
- [ ] **Step 2:** `cargo test notes` → FAIL. Cài đặt (dùng lại `load`/`save` của `store.rs`). → PASS.
- [ ] **Step 3:** Commit `feat: notes model and storage`.

### Task 2: Tô sáng trong trang EPUB

**Files:** Modify `src/reader/mod.rs`, `src/reader/epub.rs`, `assets/reader/bridge.js`

**Produces:**

```rust
pub struct ScreenRect { pub x: i32, pub y: i32, pub width: i32, pub height: i32 }  // theo widget của trình đọc
ReaderEvent::Selected { anchor: Anchor, text: String, at: ScreenRect }
ReaderEvent::SelectionCleared
ReaderEvent::HighlightClicked { id: u64, at: ScreenRect }
// thêm vào trait Reader:
fn set_highlights(&self, items: &[Highlight]);   // thay toàn bộ những gì đang vẽ
fn clear_selection(&self);
```

Tin nhắn: `{"type":"selected","cfi":..,"text":..,"rect":{x,y,width,height}}`, `{"type":"cleared"}`, `{"type":"highlight","id":7,"rect":{..}}`.

- [ ] **Step 1:** Test `parse_message`: `selection_with_cfi_and_rect`, `empty_selection_text_is_ignored`, `highlight_click`. FAIL → cài đặt → PASS.
- [ ] **Step 2:** `bridge.js`: trong sự kiện `load`, nghe `pointerup`/`selectionchange` của tài liệu chương; CFI = `view.getCFI(index, range)`; tọa độ = rect của range cộng vị trí iframe. Vẽ bằng `view.addAnnotation({value: cfi})` + sự kiện `draw-annotation` (hàm `Overlayer.highlight` / `underline` / `squiggly` / `strikethrough` theo `Mark`; ba kiểu gạch dùng màu đỏ); vẽ lại khi `create-overlay`; `show-annotation` → tin `highlight`. Chỉ gửi vào trang `id`, `cfi`, kiểu đánh dấu, không gửi nội dung ghi chú. PDF tạm cài `set_highlights`/`clear_selection` rỗng.
- [ ] **Step 3:** `cargo test && cargo clippy --all-targets -- -D warnings` sạch. Commit `feat: epub highlights`.

### Task 3: Menu, ô ghi chú, tab "Ghi chú" (xong đợt EPUB)

**Files:** Create `src/ui/selection.rs`; Modify `src/ui/sidebar.rs`, `src/ui/window.rs`, `src/ui/appearance.rs`

**Produces:** `SelectionMenu` (popover: "Chép", nút bút); `MarkEditor` (popover: danh sách kiểu, xóa, ⋮ "Sao chép đoạn này", ô ghi chú tự lưu); `Sidebar::set_notes(&[Highlight])` (gom theo chương, thẻ có biểu tượng kiểu, đoạn trích, ghi chú, ngày, nút xóa; ô "Lọc ghi chú…"). Thanh bên có ba tab theo thứ tự Mục lục, Ghi chú, Đánh dấu, mỗi tab gồm biểu tượng trên, chữ dưới (`view-list-symbolic`, `document-edit-symbolic`, `user-bookmarks-symbolic`).

- [ ] **Step 1:** Cửa sổ app: tải `Notes` khi mở sách; mọi thay đổi → `save_notes`, `set_highlights`, `set_notes`; lỗi lưu hiện `adw::AlertDialog`. Phím lật trang không giành khi menu đang mở.
- [ ] **Step 2:** Kiểm tra trên Xvfb với sách mẫu: tô, ghi chú, đổi màu, xóa, nhảy từ tab; mở lại app vẫn còn; đổi cỡ chữ vẫn đúng đoạn; ghi chú chứa `<script>` hiện nguyên văn. `cargo test` PASS. Commit `feat: highlight menu and notes tab`.

### Task 4: Chọn chữ trong PDF

**Files:** Modify `src/reader/pdf_core.rs`

**Produces:** `PdfDoc::select(&self, page: u32, from: (f64, f64), to: (f64, f64)) -> Option<(String, Vec<PdfRect>)>` (tọa độ điểm PDF).

- [ ] **Step 1:** Test trên PDF sinh bằng cairo có hai dòng chữ: `dragging_across_a_line_selects_its_text`; `dragging_backwards_gives_the_same_selection`; `two_lines_give_two_rects`; `outside_the_page_is_clamped`; `click_without_drag_selects_nothing`; `blank_page_selects_nothing`.
- [ ] **Step 2:** FAIL → cài đặt bằng `selected_text` và `selected_region` (lấy ở tỉ lệ 4 rồi chia lại) → PASS. Commit `feat: pdf text selection`.

### Task 5: Tô sáng trong trang PDF

**Files:** Modify `src/reader/pdf.rs`

**Consumes:** `PdfDoc::select`, `Highlight`, `ReaderEvent`. Cài đặt `set_highlights`, `clear_selection`.

- [ ] **Step 1:** Test hàm thuần `canvas_to_page(x, y, image_width, page_width, scale_factor) -> (f64, f64)` và `hit_test(items, page, point) -> Option<u64>` (chồng nhau thì lấy mục mới nhất). FAIL → PASS.
- [ ] **Step 2:** Kéo chuột (`gtk::GestureDrag`) gửi yêu cầu `select` sang luồng Poppler; vẽ đoạn tô phủ lên trang (multiply ở theme sáng, trong suốt ở theme tối); bấm không kéo thì `hit_test`.
- [ ] **Step 3:** Kiểm tra trên Xvfb với PDF mẫu như Task 3, thêm đổi thu phóng. `cargo test`, clippy sạch. Cập nhật README. Commit `feat: pdf highlights`.
