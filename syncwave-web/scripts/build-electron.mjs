import { build } from 'esbuild';
import { copyFile } from 'node:fs/promises';

await build({
  entryPoints: {
    main: 'electron/main.ts', preload: 'electron/preload.ts',
    'dictation-capture-preload': 'electron/dictation-capture-preload.ts',
    'dictation-overlay-preload': 'electron/dictation-overlay-preload.ts',
  },
  bundle: true, platform: 'node', format: 'cjs', target: 'node24',
  external: ['electron'], outdir: 'dist-electron', outExtension: { '.js': '.cjs' },
  sourcemap: false,
});

if (process.env.SYNCWAVE_DICTATION_NATIVE) {
  await copyFile(process.env.SYNCWAVE_DICTATION_NATIVE, 'dist-electron/syncwave-dictation-native.exe');
}
