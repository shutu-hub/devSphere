export const STICKER_BASE = '/design-assets/stickers'

export interface StickerItem {
  id: string
  label: string
  url: string
}

export const STICKERS: StickerItem[] = [
  { id: 'smile', label: '微笑', url: `${STICKER_BASE}/smile.svg` },
  { id: 'laugh', label: '大笑', url: `${STICKER_BASE}/laugh.svg` },
  { id: 'heart', label: '爱心', url: `${STICKER_BASE}/heart.svg` },
  { id: 'thumb', label: '点赞', url: `${STICKER_BASE}/thumb.svg` },
  { id: 'wow', label: '惊讶', url: `${STICKER_BASE}/wow.svg` },
  { id: 'cry', label: '流泪', url: `${STICKER_BASE}/cry.svg` },
  { id: 'angry', label: '生气', url: `${STICKER_BASE}/angry.svg` },
  { id: 'party', label: '庆祝', url: `${STICKER_BASE}/party.svg` },
  { id: 'coffee', label: '咖啡', url: `${STICKER_BASE}/coffee.svg` },
  { id: 'cat', label: '猫猫', url: `${STICKER_BASE}/cat.svg` },
  { id: 'star', label: '星星', url: `${STICKER_BASE}/star.svg` },
  { id: 'wave', label: '挥手', url: `${STICKER_BASE}/wave.svg` }
]

export function isStickerUrl(url?: string): boolean {
  return Boolean(url && url.includes(`${STICKER_BASE}/`))
}
