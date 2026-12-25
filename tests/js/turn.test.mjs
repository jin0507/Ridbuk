import test from 'node:test'
import assert from 'node:assert/strict'
import { canTurn, edgeTurn, readingDistance } from '../../assets/reader/turn.js'

const sections = [{ linear: 'no' }, {}, {}, { linear: 'no' }]
const at = (index, start, viewSize = 1000, scrolled = true) =>
    ({ scrolled, index, start, end: start + 200, viewSize, sections })

test('scrolled: nothing beyond the last or before the first section', () => {
    assert.equal(canTurn(at(2, 800), 1), false)
    assert.equal(canTurn(at(1, 0), -1), false)
})

test('scrolled: can move inside a section and between sections', () => {
    assert.equal(canTurn(at(2, 100), 1), true)
    assert.equal(canTurn(at(1, 800), 1), true)
    assert.equal(canTurn(at(2, 0), -1), true)
})

test('paginated mode is left to the paginator', () => {
    assert.equal(canTurn(at(2, 800, 1000, false), 1), true)
})

test('wheel moves to the next section only at the edge of this one', () => {
    assert.equal(edgeTurn(at(1, 800), 1), true)
    assert.equal(edgeTurn(at(1, 300), 1), false)
    assert.equal(edgeTurn(at(2, 0), -1), true)
    assert.equal(edgeTurn(at(2, 800), 1), false)
})

test('reading aloud in scrolled mode advances only by what was read', () => {
    assert.equal(readingDistance(true, 700, 48), 604)
    assert.equal(readingDistance(false, 700, 48), undefined)
})
