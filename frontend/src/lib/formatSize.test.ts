import { expect, test } from 'vitest'
import { formatSize } from './formatSize'

test('formats sizes', () => {
  expect(formatSize(0)).toBe('0 B')
  expect(formatSize(999)).toBe('999 B')
  expect(formatSize(1500)).toBe('1.5 KB')
  expect(formatSize(999_999)).toBe('1.0 MB')
  expect(formatSize(12_345_678_901)).toBe('12.3 GB')
})
