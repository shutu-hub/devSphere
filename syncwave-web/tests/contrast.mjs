import assert from 'node:assert/strict';

export async function contrast(page, label) {
  const result = await page.evaluate(() => {
    const values = [];
    const rgba = color => {
      if (color === 'transparent') return [0, 0, 0, 0];
      const parts = (color.match(/-?[\d.]+/g) ?? []).map(Number);
      if (color.startsWith('color(srgb')) return [...parts.slice(0, 3).map(v => v * 255), parts[3] ?? 1];
      if (color.startsWith('rgb')) return [...parts.slice(0, 3), parts[3] ?? 1];
      if (color.startsWith('oklch') || color.startsWith('oklab')) {
        const L = parts[0];
        const alpha = parts.length > 3 ? parts[3] : 1;
        let a, b;
        if (color.startsWith('oklch')) {
          const h = parts[2] * Math.PI / 180;
          a = parts[1] * Math.cos(h);
          b = parts[1] * Math.sin(h);
        } else {
          a = parts[1];
          b = parts[2];
        }
        const l_ = L + 0.3963377774 * a + 0.2158037573 * b;
        const m_ = L - 0.1055613458 * a - 0.0638541728 * b;
        const s_ = L - 0.0894841775 * a - 1.2914855480 * b;
        const l = l_ ** 3, m = m_ ** 3, s = s_ ** 3;
        const linear = [
          4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
          -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
          -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s,
        ];
        const compand = v => {
          const clamped = Math.min(1, Math.max(0, v));
          return (clamped <= 0.0031308 ? 12.92 * clamped : 1.055 * clamped ** (1 / 2.4) - 0.055) * 255;
        };
        return [...linear.map(compand), alpha];
      }
      throw new Error(`Unsupported computed color: ${color}`);
    };
    const over = (front, back) => {
      const a = front[3] + back[3] * (1 - front[3]);
      return [...front.slice(0, 3).map((v, i) => a ? (v * front[3] + back[i] * back[3] * (1 - front[3])) / a : 0), a];
    };
    const lum = color => color.slice(0, 3).map(v => { v /= 255; return v <= .04045 ? v / 12.92 : ((v + .055) / 1.055) ** 2.4; }).reduce((sum, v, i) => sum + v * [.2126, .7152, .0722][i], 0);
    const sample = (el, kind, text, pseudo) => {
      const glyph = getComputedStyle(el, pseudo), color = rgba(glyph.color);
      if (pseudo) color[3] *= Number(glyph.opacity);
      let fg = color, bg = [0, 0, 0, 0], opacity = 1;
      for (let target = el; target; target = target.parentElement) {
        const style = getComputedStyle(target), background = rgba(style.backgroundColor), alpha = Number(style.opacity);
        fg = over(fg, background); bg = over(bg, background);
        fg[3] *= alpha; bg[3] *= alpha; opacity *= alpha;
      }
      if (opacity === 0 || (pseudo && Number(glyph.opacity) === 0)) return;
      fg = over(fg, [255, 255, 255, 1]); bg = over(bg, [255, 255, 255, 1]);
      const a = lum(fg), b = lum(bg), ratio = (Math.max(a, b) + .05) / (Math.min(a, b) + .05);
      values.push({ text: text.slice(0, 70), kind, fg, bg, opacity, ratio });
    };
    for (const el of document.querySelectorAll('body *')) {
      if (!el.getClientRects().length || el.closest('[aria-hidden="true"], [inert]') || el.classList.contains('sr-only')) continue;
      const style = getComputedStyle(el);
      if (style.visibility === 'hidden' || style.display === 'none') continue;
      if (Array.from(el.childNodes).some(node => node.nodeType === Node.TEXT_NODE && node.textContent.trim())) sample(el, 'text', el.textContent.trim());
      if (el instanceof HTMLInputElement) {
        if (el.value) sample(el, el.readOnly ? 'readonly-value' : 'input-value', el.value);
        if (el.placeholder) sample(el, 'placeholder-style', el.placeholder, '::placeholder');
      }
    }
    return values;
  });
  const failures = result.filter(item => item.ratio < 4.5);
  assert.deepEqual(failures, [], `${label}: contrast >=4.5:1`);
  return { label, minimum: Math.min(...result.map(item => item.ratio)), samples: result.length, values: result };
}
