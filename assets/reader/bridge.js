// Cầu nối giữa app Rust và foliate-js.
import './vendor/foliate-js/view.js'
import { Overlayer } from './vendor/foliate-js/overlayer.js'
import { findMatches, joinChapters, joinPieces, plainText } from './search-text.js'
import { canTurn, edgeTurn } from './turn.js'

const send = message => webkit.messageHandlers.readbok.postMessage(JSON.stringify(message))
const fail = error => send({ type: 'error', message: String(error?.message ?? error) })

let view
let options

// Tên sách và tác giả có thể là chuỗi, đối tượng theo ngôn ngữ, hoặc danh sách.
const text = value => {
    if (!value) return null
    if (typeof value === 'string') return value
    if (Array.isArray(value)) return value.map(text).filter(Boolean).join(', ') || null
    return text(value.name ?? Object.values(value)[0])
}

const toc = items => (items ?? []).map(item => ({
    label: item.label ?? '',
    target: item.href ?? '',
    children: toc(item.subitems),
}))

const base64 = blob => new Promise(resolve => {
    const reader = new FileReader()
    reader.onload = () => resolve(reader.result.split(',')[1])
    reader.onerror = () => resolve(null)
    reader.readAsDataURL(blob)
})

// Đoạn đánh dấu: cfi -> { id, style, color }.
let marks = new Map()

// Tọa độ của một khoảng chữ so với cửa sổ (chữ nằm trong iframe của chương).
const rectOf = range => {
    const inner = range.getBoundingClientRect()
    const outer = range.startContainer.ownerDocument.defaultView.frameElement.getBoundingClientRect()
    return { x: inner.x + outer.x, y: inner.y + outer.y, width: inner.width, height: inner.height }
}

const watchSelection = (doc, index) => {
    let selected = false
    doc.addEventListener('pointerup', () => setTimeout(() => {
        const selection = doc.getSelection()
        if (!selection.rangeCount || selection.isCollapsed) return
        const range = selection.getRangeAt(0)
        const text = selection.toString()
        if (!text.trim()) return
        selected = true
        send({ type: 'selected', cfi: view.getCFI(index, range), text, rect: rectOf(range) })
    }))
    doc.addEventListener('selectionchange', () => {
        if (selected && doc.getSelection().isCollapsed) {
            selected = false
            send({ type: 'cleared' })
        }
    })
}

const drawMarks = () => {
    for (const value of marks.keys()) view.addAnnotation({ value })?.catch(console.error)
}

const setHighlights = list => {
    const next = new Map(list.map(item => [item.cfi, item]))
    for (const value of marks.keys())
        if (!next.has(value)) view?.deleteAnnotation({ value })?.catch(console.error)
    marks = next
    if (view?.renderer) drawMarks()
}

// Toàn bộ chữ trong `root` (mặc định cả chương), kèm chỗ bắt đầu của từng nút chữ.
const textOf = (doc, root = doc.body) => {
    const walker = doc.createTreeWalker(root, NodeFilter.SHOW_TEXT, {
        acceptNode: node => node.parentElement?.closest('script, style')
            ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_ACCEPT,
    })
    const nodes = []
    for (let node = walker.nextNode(); node; node = walker.nextNode()) nodes.push(node)
    const block = node => node.parentElement
        ?.closest('p, li, h1, h2, h3, h4, h5, h6, div, blockquote, td, th, dt, dd, pre') ?? root
    const { all, starts } = joinPieces(nodes.map(node => [node.nodeValue, block(node)]))
    const at = offset => {
        let i = starts.length - 1
        while (i > 0 && starts[i] > offset) i--
        return [nodes[i], offset - starts[i]]
    }
    return { all, at }
}

// Đổi số mỗi lần tìm, để lần tìm cũ tự dừng.
let searching = 0
const MAX_HITS = 500

const search = async query => {
    const id = ++searching
    // Kết quả không bắt đầu hay kết thúc bằng khoảng trắng nối đoạn.
    const needle = query.trim()
    // Luôn báo xong, để ô tìm không kẹt ở "Đang tìm…".
    const done = () => send({ type: 'search', query, hits: [], done: true })
    if (!needle) return
    if (!view?.book) return done()
    let count = 0
    for (const [index, section] of view.book.sections.entries()) {
        if (!section.createDocument) continue
        let hits = []
        // Một chương hỏng thì bỏ qua chương đó, vẫn tìm tiếp.
        try {
            const doc = await section.createDocument()
            if (id !== searching) return
            if (!doc.body) continue
            const { all, at } = textOf(doc)
            hits = findMatches(all, needle).slice(0, MAX_HITS - count).map(([from, to]) => {
                const range = doc.createRange()
                range.setStart(...at(from))
                // Điểm cuối nằm sau ký tự cuối, cùng nút với ký tự đó.
                const [node, offset] = at(to - 1)
                range.setEnd(node, offset + 1)
                return {
                    cfi: view.getCFI(index, range),
                    excerpt: all.slice(Math.max(0, from - 30), to + 30).replace(/\s+/g, ' '),
                    label: view.getProgressOf(index, range).tocItem?.label?.trim() ?? '',
                }
            })
        } catch (error) {
            console.error(error)
        }
        count += hits.length
        if (hits.length) send({ type: 'search', query, hits, done: false })
        if (count >= MAX_HITS) break
    }
    done()
}

// Chữ trong `root` để in, kể cả chỗ ngắt dòng <br>.
const readable = (doc, root = doc.body) => {
    const walker = doc.createTreeWalker(root, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT, {
        acceptNode: node => node.nodeType === 1
            ? node.localName === 'script' || node.localName === 'style'
                ? NodeFilter.FILTER_REJECT
                : node.localName === 'br' ? NodeFilter.FILTER_ACCEPT : NodeFilter.FILTER_SKIP
            : NodeFilter.FILTER_ACCEPT,
    })
    const block = node => node.parentElement
        ?.closest('p, li, h1, h2, h3, h4, h5, h6, div, blockquote, td, th, dt, dd, pre') ?? root
    const pieces = []
    for (let node = walker.nextNode(); node; node = walker.nextNode())
        pieces.push([node.nodeType === 1 ? null : node.nodeValue, block(node)])
    return plainText(pieces)
}

// Sách toàn hình (truyện tranh) không có chữ: không mở hộp in trống.
const sendPrint = text => { if (text) send({ type: 'printText', text }) }

const printChapter = () => {
    const doc = view?.renderer?.getContents()[0]?.doc
    if (doc?.body) sendPrint(readable(doc))
}

const printBook = async () => {
    const chapters = []
    for (const section of view?.book?.sections ?? []) {
        if (section.linear === 'no' || !section.createDocument) continue
        // Một chương hỏng thì bỏ qua chương đó.
        try {
            const doc = await section.createDocument()
            if (doc.body) chapters.push(readable(doc))
        } catch (error) {
            console.error(error)
        }
    }
    sendPrint(joinChapters(chapters))
}

const applyOptions = () => {
    const { renderer } = view
    if (!renderer) return
    renderer.setAttribute('flow', options.scrolled ? 'scrolled' : 'paginated')
    renderer.setAttribute('max-inline-size', `${options.maxWidth}px`)
    // foliate: `margin` là lề trên dưới (px), `gap` là lề trái phải (% bề rộng).
    renderer.setAttribute('margin', `${options.margin}px`)
    const gap = Math.min(25, options.margin * 100 / Math.max(1, view.clientWidth))
    renderer.setAttribute('gap', `${gap}%`)
    renderer.setAttribute('max-column-count', String(options.columns))
    renderer.setStyles?.(options.css)
    view.style.setProperty('--overlayer-highlight-opacity', options.dark ? '.3' : '.45')
    view.style.setProperty('--overlayer-highlight-blend-mode', options.dark ? 'normal' : 'multiply')
}

const turnState = () => {
    const { renderer, book } = view
    return {
        scrolled: options.scrolled,
        index: renderer.getContents()[0]?.index ?? 0,
        start: renderer.start,
        end: renderer.end,
        viewSize: renderer.viewSize,
        sections: book.sections,
    }
}

// Mọi lần lật đều qua đây: xem turn.js.
const turn = dir => {
    if (!view?.renderer || !canTurn(turnState(), dir)) return
    dir > 0 ? view.next() : view.prev()
}

// Lăn chuột để lật trang.
let lastWheel = 0
const onWheel = event => {
    // Chế độ cuộn thì để trang tự cuộn, chỉ sang phần khác khi đã tới mép.
    if (options.scrolled && !edgeTurn(turnState(), Math.sign(event.deltaY))) return
    const now = Date.now()
    if (now - lastWheel < 250 || Math.abs(event.deltaY) < 1) return
    lastWheel = now
    turn(Math.sign(event.deltaY))
}

const open = async args => {
    options = args
    marks = new Map((args.highlights ?? []).map(item => [item.cfi, item]))
    const response = await fetch('readbok://app/book')
    if (!response.ok) throw new Error('không đọc được file')
    // Đuôi tên file cho foliate-js biết đây là loại sách nào.
    const file = new File([await response.blob()], args.fileName)

    view = document.createElement('foliate-view')
    view.addEventListener('relocate', ({ detail }) => send({
        type: 'relocate',
        cfi: detail.cfi,
        fraction: detail.fraction ?? 0,
        chapter: detail.tocItem?.label?.trim() ?? null,
        location: detail.location ?? null,
        time: detail.time ?? null,
    }))
    view.addEventListener('external-link', event => event.preventDefault())
    view.addEventListener('load', ({ detail }) => {
        detail.doc.addEventListener('wheel', onWheel, { passive: true })
        watchSelection(detail.doc, detail.index)
    })
    view.addEventListener('draw-annotation', ({ detail }) => {
        const mark = marks.get(detail.annotation.value)
        if (mark) detail.draw(Overlayer[mark.style], { color: mark.color })
    })
    // Lớp vẽ được gắn sau sự kiện này, nên đợi một nhịp.
    view.addEventListener('create-overlay', () => setTimeout(drawMarks))
    view.addEventListener('show-annotation', ({ detail }) => {
        const mark = marks.get(detail.value)
        // Thả chuột sau khi bôi đen cũng tính là bấm: lúc đó người đọc đang chọn chữ.
        if (!detail.range.startContainer.ownerDocument.getSelection().isCollapsed) return
        if (mark) send({ type: 'highlight', id: mark.id, rect: rectOf(detail.range) })
    })
    document.body.append(view)
    await view.open(file)

    const { metadata } = view.book
    const cover = await Promise.resolve(view.book.getCover?.()).catch(() => null)
    send({
        type: 'ready',
        // Truyện tranh lấy tên file làm tên sách: ở đây đó chỉ là tên tạm.
        title: args.fileName.endsWith('.cbz') ? null : text(metadata?.title),
        author: text(metadata?.author),
        cover: cover ? await base64(cover) : null,
        toc: toc(view.book.toc),
        ticks: view.getSectionFractions(),
        // Sách bố cục cố định không có lớp vẽ, đánh dấu sẽ không hiện.
        fixed: view.isFixedLayout,
        info: [
            ['Nhà xuất bản', text(metadata?.publisher)],
            ['Ngôn ngữ', text(metadata?.language)],
            ['Xuất bản', text(metadata?.published)],
            ['Chủ đề', text(metadata?.subject)],
        ].filter(([, value]) => value),
    })
    applyOptions()
    // Sách bị thay bằng bản ngắn hơn: vị trí cũ không còn thì mở từ đầu, không để trang trắng.
    let lastLocation = args.lastLocation
    if (lastLocation) {
        const resolved = view.resolveNavigation(lastLocation)
        if (!view.book.sections[resolved?.index]) lastLocation = null
    }
    await view.init({ lastLocation, showTextStart: true })
}

globalThis.readbok = {
    open: args => { open(args).catch(fail) },
    next: () => { turn(1) },
    prev: () => { turn(-1) },
    goTo: target => { view?.goTo(target) },
    goToFraction: fraction => { view?.goToFraction(fraction) },
    setHighlights,
    printChapter,
    printBook: () => { printBook().catch(console.error) },
    search: query => { search(query).catch(console.error) },
    showMatch: cfi => { view?.select(cfi) },
    clearSelection: () => {
        for (const { doc } of view?.renderer?.getContents() ?? []) doc.getSelection().removeAllRanges()
    },
    apply: args => {
        options = args
        if (view) applyOptions()
    },
}

send({ type: 'boot' })
