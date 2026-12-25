import test from 'node:test'
import assert from 'node:assert/strict'
import { findMatches, joinPieces, plainText } from '../../assets/reader/search-text.js'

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

test('plain text keeps one paragraph per block and one line per <br>', () => {
    const pieces = [
        ['It was the best\nof times, it was\n  the worst.', 'p1'],
        ['người ta,', 'p2'], [null, 'p2'], ['Chữ tài', 'p2'],
        ['   ', 'div'],
    ]
    assert.equal(plainText(pieces), 'It was the best of times, it was the worst.\n\nngười ta,\nChữ tài')
})
