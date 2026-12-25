# Mã bên thứ ba

- `foliate-js/`: https://github.com/johnfactotum/foliate-js, commit `78914aef4466eb960965702401634c2cb348e9b1` (MIT). Chỉ chép các file cần cho EPUB. Sửa đúng một chỗ, đánh dấu "Readbok:" trong `paginator.js` (`#scrollTo`): lần cuộn đầu sau khi nhảy trang bị bỏ qua ở chế độ cuộn.
- `foliate-js/vendor/zip.js`: zip.js (BSD-3-Clause), lấy kèm từ foliate-js.
- `mobi.js`, `fb2.js`, `comic-book.js`, `vendor/fflate.js` (MIT): chép từ bản foliate-js đi kèm Foliate (snap, bản dựng 1977) trên máy, không sửa. Bản đó khác commit ở trên.
- Giấy phép thư viện đi kèm: `vendor/fflate.js` xem `foliate-js/vendor/fflate.LICENSE` (MIT); `vendor/zip.js` là zip.js của Gildas Lormeau (BSD-3-Clause, https://github.com/gildas-lormeau/zip.js).
