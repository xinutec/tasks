import { describe, expect, it } from 'vitest';

import { oneLine } from './subject';

describe('oneLine', () => {
  it('joins pasted lines with one space, whatever was around the break', () => {
    expect(oneLine('first  \r\n\n  second\nthird')).toBe('first second third');
  });

  it('leaves the spaces inside a line alone', () => {
    expect(oneLine('a  b ')).toBe('a  b ');
  });
});
