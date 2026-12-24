import test from 'node:test'
import assert from 'node:assert/strict'
import { findMatches, joinPieces } from '../../assets/reader/search-text.js'

const found = (text, query) => findMatches(text, query).map(([a, b]) => text.slice(a, b))

test('ignores case, including Vietnamese letters', () => {
    assert.deepEqual(found('Trôi đi, TRÔI MÃI', 'trôi'), ['Trôi', 'TRÔI'])
})

test('matches text stored decomposed with a composed query, and keeps offsets', () => {
    const text = 'xin chào bạn'.normalize('NFD')
    assert.deepEqual(found(text, 'chào'), ['chào'.normalize('NFD')])
})

test('line breaks and runs of spaces match a single space', () => {
    assert.deepEqual(found('trang\n   giấy', 'trang giấy'), ['trang\n   giấy'])
})

test('blank query finds nothing, matches do not overlap', () => {
    assert.deepEqual(found('aaaa', '  '), [])
    assert.deepEqual(found('aaaa', 'aa'), ['aa', 'aa'])
})

test('paragraphs are separated, offsets still point into the right piece', () => {
    const { all, starts } = joinPieces([['một trang nữa.', 'p1'], ['Đoạn ', 'p2'], ['hai', 'p2']])
    assert.equal(all, 'một trang nữa.\nĐoạn hai')
    assert.deepEqual(starts, [0, 15, 20])
})
