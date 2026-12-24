//! Phần chung của các trình đọc.

use serde::{Deserialize, Serialize};

/// Vị trí trong sách: CFI/href của EPUB, hoặc số trang PDF tính từ 0.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Location {
    Epub(String),
    Pdf(u32),
}
