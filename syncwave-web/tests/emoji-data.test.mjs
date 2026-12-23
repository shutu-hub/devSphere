import test from 'node:test';
import assert from 'node:assert/strict';
import {
  EMOJI_CATEGORIES, emojiCount, emojiName, searchEmoji,
} from '../src/features/stickers/emoji-data.ts';

test('static Unicode emoji data has categories, Chinese search, and no runtime source', () => {
  assert.ok(EMOJI_CATEGORIES.length >= 6);
  assert.equal(EMOJI_CATEGORIES.some(item => item.label === '笑脸'), true);
  assert.ok(emojiCount() >= 100);
  assert.ok(searchEmoji('笑').length > 0);
  assert.ok(searchEmoji('heart').length > 0 || searchEmoji('心').length > 0);
  assert.ok(searchEmoji('心').some(entry => entry.value === '❤️'));
  assert.ok(searchEmoji('狗').some(entry => entry.value === '🐶'));
  assert.equal(searchEmoji('绝对没有这个表情').length, 0);
  assert.equal(emojiName('❤️'), '红心');
  for (const category of EMOJI_CATEGORIES) {
    for (const entry of category.entries) {
      assert.equal(typeof entry.value, 'string');
      assert.ok(entry.value.length > 0);
      assert.ok(entry.name.length > 0);
      assert.ok(Array.isArray(entry.keywords));
    }
  }
});
