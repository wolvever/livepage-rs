import {pathToFileURL} from 'node:url';

export async function projectVite(project) {
  // Vite 4 resolves to a CommonJS wrapper with no statically named exports.
  const mod=await import(pathToFileURL(project.resolve('vite')));
  return mod.createServer&&mod.build?mod:mod.default??mod;
}
