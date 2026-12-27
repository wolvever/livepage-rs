// Copy beside the pinned SolidStart config. The preview MDX compiler
// sometimes loses the theme provider during a route refresh.
import base from './vite.config';
export default {
  ...base,
  plugins: [{
    name: 'explicit-mdx-theme',
    enforce: 'pre',
    transform(src, id) {
      if (!id.split('?')[0].endsWith('index.mdx') || !src.includes('<QuickLinks') || src.includes('import { QuickLinks }')) return;
      return src.replace(/^(---\r?\n[\s\S]*?\r?\n---\r?\n)/, '$1\nimport { QuickLinks } from "/osmium/src/ui/quick-links.tsx";\n\n');
    }
  }, ...base.plugins],
  resolve: {...base.resolve,dedupe:[...base.resolve.dedupe,'solid-js','@solidjs/router']},
  optimizeDeps: {
    ...base.optimizeDeps,
    include: [...(base.optimizeDeps?.include??[]),'source-map-js','error-stack-parser','@orama/core','@solid-primitives/marker','@solid-primitives/platform'],
  }
}
