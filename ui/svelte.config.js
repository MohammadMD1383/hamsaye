import { vitePreprocess } from '@sveltejs/vite-plugin-svelte'
export default {
  preprocess: vitePreprocess(),
  compilerOptions: { warningFilter: (w) => !/(class_directive|const_tag|action)_deprecated|a11y_autoplay/.test(w.code) },
}
