import {
  parse,
  parseCache,
  compileScript,
  compileTemplate,
  compileStyle,
} from '@vue/compiler-sfc/dist/compiler-sfc.esm-browser.js';

export function compileVue(filename, source) {
  const {descriptor, errors} = parse(source, {filename, sourceMap: false});
  // The browser build stores all previous SFC texts in a Map. The Rust graph retains the latest output.
  parseCache.clear();
  if (errors.length) throw errors[0];
  const {script, scriptSetup, template, styles} = descriptor;
  if (
    !template ||
    template.lang ||
    styles.some((block) => block.lang || block.module) ||
    [script, scriptSetup, template, ...styles].some((block) => block?.src)
  ) {
    throw new Error('Use an inline template and plain CSS for preview');
  }
  const id = 'data-v-' + [...filename].map((c) => c.charCodeAt(0).toString(16)).join('');
  const scoped = styles.some((block) => block.scoped);
  const compiled = script || scriptSetup ? compileScript(descriptor, {id, genDefaultAs: '__component'}) : null;
  const view = compileTemplate({
    source: template.content,
    filename,
    id,
    scoped,
    compilerOptions: {bindingMetadata: compiled?.bindings},
  });
  if (view.errors.length) throw view.errors[0];
  const css = styles
    .map((block) => {
      const result = compileStyle({source: block.content, filename, id, scoped: block.scoped === true});
      if (result.errors.length) throw result.errors[0];
      return result.code;
    })
    .join('\n');
  const code = [
    compiled?.content ?? 'const __component = {}',
    view.code,
    '__component.render = render',
    scoped ? `__component.__scopeId = "${id}"` : '',
    'export default __component',
  ].join('\n');
  return {code, css};
}
