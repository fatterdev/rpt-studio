// URL of the engine asset next to the bundled output (esbuild `?url` → file loader).
declare module "*.wasm?url" {
  const wasmUrl: string;
  export default wasmUrl;
}