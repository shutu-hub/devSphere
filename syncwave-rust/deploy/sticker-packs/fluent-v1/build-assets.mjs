import { createHash } from 'node:crypto';
import { copyFile, mkdir, readFile, writeFile } from 'node:fs/promises';
import { createRequire } from 'node:module';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const [inputDirectory, resvgModule] = process.argv.slice(2);
if (!inputDirectory || !resvgModule) throw new Error('Expected an input directory and the @resvg/resvg-js module path');

const { Resvg } = createRequire(import.meta.url)(path.resolve(resvgModule));
const directory = path.dirname(fileURLToPath(import.meta.url));
const source = JSON.parse(await readFile(path.join(directory, 'catalog-source.json'), 'utf8'));
const manifest = { license: 'MIT', upstreamCommit: source.upstreamCommit, packs: [] };

for (const pack of source.packs) {
  const packDirectory = path.join(directory, pack.slug);
  await mkdir(packDirectory, { recursive: true });
  const items = [];
  for (const item of source.items) {
    const baseName = item.directory.toLowerCase().replaceAll(' ', '_');
    const asset = await readFile(path.join(inputDirectory, `${pack.slug}-${baseName}_${pack.suffix}`));
    const png = pack.directory === 'Flat'
      ? new Resvg(asset, { fitTo: { mode: 'width', value: 128 } }).render().asPng()
      : asset;
    const fileName = `${baseName}.png`;
    await writeFile(path.join(packDirectory, fileName), png);
    items.push({
      slug: baseName.replaceAll('_', '-'),
      title: item.title,
      keywords: item.keywords,
      path: `${pack.slug}/${fileName}`,
      sha256: createHash('sha256').update(png).digest('hex'),
    });
  }
  manifest.packs.push({ slug: pack.slug, title: pack.title, items });
}

await copyFile(path.join(inputDirectory, 'LICENSE'), path.join(directory, 'LICENSE'));
await writeFile(path.join(directory, 'manifest.json'), JSON.stringify(manifest, null, 2) + '\n');
