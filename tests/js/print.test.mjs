import test from 'node:test'
import assert from 'node:assert/strict'
import { joinChapters } from '../../assets/reader/search-text.js'

test('chapters are separated and empty ones leave no gap', () => {
    assert.equal(joinChapters(['Một', '', 'Hai']), 'Một\n\n\nHai')
    assert.equal(joinChapters(['', '']), '')
})
