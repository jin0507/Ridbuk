// Lật trang ở chế độ cuộn. foliate-js (giữ nguyên, không sửa) tự khóa luôn khi được bảo
// đi quá đầu hoặc cuối sách, nên phải chặn từ bên ngoài.

const atEdge = ({ start, end, viewSize }, dir) => dir > 0 ? viewSize - end <= 2 : start <= 0

const hasNeighbour = ({ sections, index }, dir) => {
    for (let i = index + dir; i >= 0 && i < sections.length; i += dir)
        if (sections[i]?.linear !== 'no') return true
    return false
}

// Còn chỗ để đi theo hướng `dir` (1 hoặc -1) không.
export const canTurn = (state, dir) =>
    !state.scrolled || !atEdge(state, dir) || hasNeighbour(state, dir)

// Con lăn chỉ cần lật phần khi đã cuộn hết phần hiện tại.
export const edgeTurn = (state, dir) => atEdge(state, dir) && hasNeighbour(state, dir)
