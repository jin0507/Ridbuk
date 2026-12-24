// Cầu nối giữa app Rust và foliate-js.
import './vendor/foliate-js/view.js'
import { Overlayer } from './vendor/foliate-js/overlayer.js'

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

const applyOptions = () => {
    const { renderer } = view
    if (!renderer) return
    renderer.setAttribute('flow', 'paginated')
    // foliate: `margin` là lề trên dưới (px), `gap` là lề trái phải (% bề rộng).
    renderer.setAttribute('margin', `${options.margin}px`)
    const gap = Math.min(25, options.margin * 100 / Math.max(1, view.clientWidth))
    renderer.setAttribute('gap', `${gap}%`)
    renderer.setAttribute('max-column-count', String(options.columns))
    renderer.setStyles?.(options.css)
    view.style.setProperty('--overlayer-highlight-opacity', options.dark ? '.3' : '.45')
    view.style.setProperty('--overlayer-highlight-blend-mode', options.dark ? 'normal' : 'multiply')
}

// Lăn chuột để lật trang.
let lastWheel = 0
const onWheel = event => {
    const now = Date.now()
    if (now - lastWheel < 250 || Math.abs(event.deltaY) < 1) return
    lastWheel = now
    event.deltaY > 0 ? view.next() : view.prev()
}

const open = async args => {
    options = args
    marks = new Map((args.highlights ?? []).map(item => [item.cfi, item]))
    const response = await fetch('readbok://app/book')
    if (!response.ok) throw new Error('không đọc được file')
    const file = new File([await response.blob()], 'book.epub', { type: 'application/epub+zip' })

    view = document.createElement('foliate-view')
    view.addEventListener('relocate', ({ detail }) => send({
        type: 'relocate',
        cfi: detail.cfi,
        fraction: detail.fraction ?? 0,
        chapter: detail.tocItem?.label?.trim() ?? null,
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
        if (mark) send({ type: 'highlight', id: mark.id, rect: rectOf(detail.range) })
    })
    document.body.append(view)
    await view.open(file)

    const { metadata } = view.book
    const cover = await Promise.resolve(view.book.getCover?.()).catch(() => null)
    send({
        type: 'ready',
        title: text(metadata?.title),
        author: text(metadata?.author),
        cover: cover ? await base64(cover) : null,
        toc: toc(view.book.toc),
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
    next: () => { view?.next() },
    prev: () => { view?.prev() },
    goTo: target => { view?.goTo(target) },
    goToFraction: fraction => { view?.goToFraction(fraction) },
    setHighlights,
    clearSelection: () => {
        for (const { doc } of view?.renderer?.getContents() ?? []) doc.getSelection().removeAllRanges()
    },
    apply: args => {
        options = args
        if (view) applyOptions()
    },
}

send({ type: 'boot' })
