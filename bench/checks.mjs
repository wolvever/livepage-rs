// Paths are relative to the selected app. Each edit changes actual app content.
// The project engine runs foreground package scripts in a disposable workspace.
export const checks = {
  'gabrielecirulli/2048':['native','index.html','New Game'],
  'bradtraversy/50projects50days':['native','index.html','Explore The World'],
  'doublespeakgames/adarkroom':['native','script/room.js','light fire'],
  'simonw/tools':['single','word-counter.html','Add new section'],
  'tastejs/todomvc':['project','src/index.html','todos'],
  'hakimel/reveal.js':['project','index.html','Slide 1'],
  'midudev/aprendiendo-react':['native','src/App.jsx','Miguel Ángel Durán'],
  'alan2207/bulletproof-react':['project','src/app/routes/landing.tsx','Bulletproof React'],
  'usememos/memos':['vite','src/components/AppSidebar/SidebarAccount.tsx','Sign in to Memos'],
  'excalidraw/excalidraw':['project','components/AppWelcomeScreen.tsx','Browser storage can be cleared unexpectedly.'],
  'TanStack/query':['native','src/index.tsx','✨'],
  'gothinkster/react-redux-realworld-example-app':['native','src/components/Home/Banner.js','A place to share your knowledge.'],
  'taniarascia/takenote':['project','src/client/components/LandingPage.tsx','A web-based notes app for developers.'],
  'shadcn-ui/taxonomy':['project','app/(marketing)/layout.tsx','Login'],
  'vercel/commerce':['project','components/layout/footer.tsx','All rights reserved.'],
  'tldraw/make-real':['project','app/components/MakeRealButton.tsx','Make Real'],
  'remix-run/indie-stack':['project','app/routes/_index.tsx','Log In'],
  'antfu/vitesse-lite':['vite','src/pages/index.vue','Vitesse Lite'],
  'antfu/vitesse':['vite','src/pages/index.vue','Vitesse'],
  'CorentinTh/it-tools':['vite','src/layouts/base.layout.vue','IT-Tools'],
  'louislam/uptime-kuma':['vite','src/pages/SetupDatabase.vue','Uptime Kuma'],
  'PanJiaChen/vue-element-admin':['project','src/views/login/index.vue','Login Form'],
  'vuejs/docs':['project','.vitepress/theme/components/Home.vue','Get Started'],
  'nuxt/hackernews':['project','utils/api.ts','Ask'],
  'elk-zone/elk':['project','locales/en.json','Sign in'],
  'sveltejs/realworld':['project','src/routes/+page.svelte','A place to share your knowledge.'],
  'solidjs/solid-docs':['project','src/routes/(0)index.mdx','Solid is a modern JavaScript framework'],
  'preactjs/preact-www':['project','content/en/index.md','Switch to Preact'],
  'satnaing/astro-paper':['project','src/pages/index.astro','Mingalaba'],
  'gothinkster/angular-realworld-example-app':['project','src/app/core/layout/header.component.html','Sign in']
};

// Bypass compound scripts with unrelated API servers, mock clients or
// duplicate content watchers. Keep the upstream compiler and its config.
export const frontend = {
  'elk-zone/elk':['nuxt','dev','--no-fork'],
  'solidjs/solid-docs':['vite','dev','--config','livepage.config.ts'],
  'remix-run/indie-stack':['remix','dev','--manual'],
  'shadcn-ui/taxonomy':['next','dev'],
  'taniarascia/takenote':['webpack','serve','--config','config/webpack.dev.js'],
};
