// Tìm chữ: không phân biệt hoa thường, dạng dựng sẵn hay tổ hợp, và số lượng khoảng trắng.
// Trả về [đầu, cuối] theo vị trí trong chuỗi gốc.

// Chuẩn hóa từng cụm (chữ cái kèm dấu) và nhớ chỗ của nó trong chuỗi gốc.
const fold = text => {
    let out = ''
    const starts = [], ends = []
    for (const match of text.matchAll(/\s+|\P{M}\p{M}*|\p{M}+/gu)) {
        const piece = /^\s/u.test(match[0]) ? ' ' : match[0].normalize('NFC').toLowerCase()
        for (let i = 0; i < piece.length; i++) {
            starts.push(match.index)
            ends.push(match.index + match[0].length)
        }
        out += piece
    }
    return { out, starts, ends }
}

// Nối các mẩu chữ [chữ, khối chứa nó]; sang khối khác thì chen xuống dòng.
export const joinPieces = pieces => {
    let all = ''
    const starts = []
    let last
    for (const [text, block] of pieces) {
        if (last !== undefined && block !== last) all += '\n'
        last = block
        starts.push(all.length)
        all += text
    }
    return { all, starts }
}

// Chữ để đọc và in: mỗi khối một đoạn, mỗi <br> (mẩu `null`) một dòng.
// Xuống dòng trong file nguồn chỉ là khoảng trắng.
export const plainText = pieces => {
    const paragraphs = []
    let lines, last
    for (const [text, block] of pieces) {
        if (!lines || block !== last) paragraphs.push(lines = [''])
        last = block
        if (text === null) lines.push('')
        else lines[lines.length - 1] += text
    }
    return paragraphs
        .map(lines => lines.map(line => line.replace(/\s+/g, ' ').trim()).filter(Boolean).join('\n'))
        .filter(Boolean)
        .join('\n\n')
}

// Cả cuốn: mỗi chương cách nhau hai dòng trống.
export const joinChapters = chapters => chapters.filter(Boolean).join('\n\n\n')

export const findMatches = (text, query) => {
    const needle = fold(query).out
    if (!needle.trim()) return []
    const { out, starts, ends } = fold(text)
    const found = []
    for (let at = out.indexOf(needle); at !== -1; at = out.indexOf(needle, at + needle.length))
        found.push([starts[at], ends[at + needle.length - 1]])
    return found
}
