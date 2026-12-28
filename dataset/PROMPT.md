# Generate 100 React and Vue applications

Build one independently runnable Vite application per row below. Use Node 24 for the backend, React 18 with TSX or Vue 3 with TypeScript and single-file components. Use JSX where the row requests it. Use the exact library or file format in each row. Pin the versions from the dataset manifest.

Give the page its title as an h1. Fetch [2, 4, 6] from a local Node service using the transport in the row. Use that data and the named technology to implement the action. Add the controls the action needs. Disable the action until the data is ready. Save the computed number through the server and show its receipt in an output element. The receipt must read “Saved N!” where N is the number the server received. Do not hardcode that number.

Test in Chrome. Run the action, then change the component to add one to the result and change its data-version from 0 to 1. Verify the updated receipt without manually reloading. Build the application and verify the new behavior in a clean context. Use touch and a 390 × 844 viewport for mobile apps. Test the desktop builds in Electron as well.

The examples in the archive are the reference implementations. For an exact reproduction, run the generator in the repository.

| ID | App | UI | Required feature | Service | Action | Expected number |
|---|---|---|---|---|---|---:|
| 001 | Shift register | React | JSX | http | Total hours | 12 |
| 002 | Solar stations | Vue | SFC scoped CSS | http | Peak output | 6 |
| 003 | Delivery zones | React | TSX + CSS modules | http | Charge by zone | 18 |
| 004 | Line efficiency | Vue | Vue CSS modules | http | Average output | 4 |
| 005 | Exchange rates | React | JSON default import | http | Convert | 20 |
| 006 | Tax rules | Vue | JSON named import | http | Apply tax | 9 |
| 007 | Reading queue | React | raw Markdown | http | Count words | 4 |
| 008 | Icon inventory | Vue | SVG URL | http | Measure icon | 2 |
| 009 | Prize pool | React | Dynamic TS import | http | Split evenly | 10 |
| 010 | Image presets | Vue | Eager glob | http | Count presets | 2 |
| 011 | Report library | React | Lazy glob | http | Run report | 48 |
| 012 | Basket discounts | Vue | Vite alias | http | Apply discount | 5 |
| 013 | Build quota | React | Vite define | http | Remaining slots | 14 |
| 014 | Meal planner | Vue | SCSS variables | http | Portions | 24 |
| 015 | Room booking | React | Less nesting | http | Book nights | 4 |
| 016 | Media budget | Vue | CSS import | http | Scale reach | 16 |
| 017 | Survey score | React | Worker module | http | Calculate score | 4 |
| 018 | Transit map | Vue | Public JSON asset | http | Read connections | 8 |
| 019 | Badge printer | React | PostCSS transform | http | Print pairs | 6 |
| 020 | Pricing console | Vue | Vite virtual module | http | Quote seats | 32 |
| 021 | Warehouse pick list | React | Zustand | http | Reserve stock | 11 |
| 022 | Rent ledger | Vue | Pinia | http | Post rent | 240 |
| 023 | Credit wallet | React | Redux Toolkit + React Redux | http | Deposit | 42 |
| 024 | Album explorer | Vue | Vue Router | http | Bookmark track | 9 |
| 025 | Hotel search | React | React Router | http | Save stay | 12 |
| 026 | Transit departures | Vue | TanStack Vue Query | http | Cache departure | 6 |
| 027 | Stock alerts | React | TanStack React Query | http | Check price | 40 |
| 028 | Bilingual flashcards | Vue | Vue I18n | http | Score translation | 5 |
| 029 | Event registration | React | React Hook Form + Zod | http | Validate group | 9 |
| 030 | Project planner | Vue | VueUse storage | http | Save sprint | 14 |
| 031 | Time sheet | React | date-fns | http | Bill days | 10 |
| 032 | Countdown board | Vue | Day.js | http | Count weekends | 4 |
| 033 | Draft composer | React | React Markdown | http | Publish headings | 2 |
| 034 | Article preview | Vue | Marked | http | Record paragraphs | 2 |
| 035 | Color palette | React | styled-components | http | Save swatches | 2 |
| 036 | Sales pipeline | Vue | Emotion CSS | http | Count deals | 3 |
| 037 | Approval inbox | React | XState | http | Approve | 3 |
| 038 | Altitude readings | Vue | RxJS | http | Sum high readings | 10 |
| 039 | Budget copy | React | Immer | http | Duplicate with buffer | 22 |
| 040 | Parcel sorter | Vue | Lodash ES | http | Pack boxes | 2 |
| 041 | Order desk | React | Express + React hydration + decimal pricing | express | Issue invoice | 28 |
| 042 | Volunteer roster | Vue | Express + Vue hydration + CSV | express | Add volunteers | 5 |
| 043 | Support requests | React | Fastify + Nano ID | fastify | Issue ticket | 12 |
| 044 | Package audit | Vue | Fastify + YAML | fastify | Report missing | 5 |
| 045 | Seat reservations | React | Hono + optimistic UI | hono | Confirm seats | 4 |
| 046 | Receipts archive | Vue | Hono + SuperJSON | hono | Archive days | 15 |
| 047 | Auction room | React | WebSocket + numeric input | socket | Place bid | 13 |
| 048 | Team presence | Vue | WebSocket + computed ref | socket | Count online | 2 |
| 049 | Error stream | React | SSE + grouping | sse | Open incidents | 2 |
| 050 | Air quality | Vue | SSE + SVG plot | sse | Store peak | 60 |
| 051 | Film ratings | React | GraphQL query and mutation | graphql | Rate film | 4 |
| 052 | Stock replenishment | Vue | GraphQL + reactive form | graphql | Restock | 9 |
| 053 | Parts database | React | SQLite + sorted records | sqlite | Select median | 4 |
| 054 | Purchase journal | Vue | SQLite + checkboxes | sqlite | Post order | 8 |
| 055 | Sensor files | React | Octet stream + typed arrays | binary | Record checksum | 0 |
| 056 | Signal strength | Vue | Binary stream + Canvas | binary | Record sample | 12 |
| 057 | Shipping quote | React | URL-encoded form + reducer | form | Submit quote | 10 |
| 058 | Course signup | Vue | URL-encoded form + radio group | form | Enroll | 6 |
| 059 | Dispatch queue | React | Axios + priority bands | axios | Dispatch priority | 4 |
| 060 | Polling service | Vue | Axios + Vue watch | axios | Record changes | 3 |
| 061 | Trail marker | React | Geolocation | http | Mark latitude | 42 |
| 062 | Taxi pickup | Vue | Capacitor web runtime | http | Find driver | 2 |
| 063 | Transit pass | React | React Native Web | http | Validate rides | 6 |
| 064 | Drink tracker | Vue | Touch events | http | Log glasses | 2 |
| 065 | Parcel scanner | React | File upload + Blob | http | Record label | 5 |
| 066 | Route import | Vue | FileReader | http | Import segments | 5 |
| 067 | Grocery basket | React | IndexedDB via Dexie | http | Store total | 12 |
| 068 | Saved locations | Vue | idb-keyval | http | Pin stop | 4 |
| 069 | Field inspection | React | Service worker registration | http | Check offline support | 1 |
| 070 | Emergency contacts | Vue | Cache Storage | http | Back up contacts | 3 |
| 071 | Room controls | React | Pointer input | http | Set temperature | 23 |
| 072 | Weather tile | Vue | Media queries | http | Save layout width | 390 |
| 073 | Guided breathing | React | CSS animation + reduced motion | http | Check motion preference | 1 |
| 074 | Language selector | Vue | Mobile locale | http | Select language | 33 |
| 075 | Night reader | React | Dark mode | http | Record theme | 1 |
| 076 | Travel cash | Vue | Numeric keypad | http | Convert amount | 100 |
| 077 | Boarding reminder | React | Session storage | http | Keep boarding time | 1230 |
| 078 | Gym laps | Vue | Device touch capability | http | Start lap | 3 |
| 079 | Audio memo | React | Web Audio offline rendering | http | Measure frames | 256 |
| 080 | Pharmacy pickup | Vue | Vue Teleport + touch | http | Confirm pickup | 6 |
| 081 | Command palette | React | Keyboard shortcuts | http | Run command | 8 |
| 082 | Window manager | Vue | Tauri API web fallback | http | Count panels | 3 |
| 083 | Dialog editor | React | React DOM portal | http | Confirm dialog | 12 |
| 084 | Project tree | Vue | Vue recursive component | http | Count files | 3 |
| 085 | Metrics studio | React | Chart.js | http | Record series | 3 |
| 086 | Codec monitor | Vue | WebAssembly ?init | http | Validate module | 1 |
| 087 | CAD estimates | React | Vite transform hook | http | Price drawing | 26 |
| 088 | Log indexing | Vue | Worker import | http | Index logs | 3 |
| 089 | Icon catalogue | React | Lucide React | http | Count icons | 2 |
| 090 | Menu positioner | Vue | Floating UI | http | Save alignment | 1 |
| 091 | Custom controls | React | Lit element | http | Measure gauge | 18 |
| 092 | Spreadsheet view | Vue | Vue slot table | http | Sum selected cells | 12 |
| 093 | Backup console | React | Origin private file system | http | Write restore point | 10 |
| 094 | Notification center | Vue | Mitt event bus | http | Dispatch notification | 3 |
| 095 | Stylesheet inspector | React | CSS inline query | http | Inspect rules | 1 |
| 096 | Workspace navigator | Vue | Vue Router web history | http | Record route | 1 |
| 097 | Data dictionary | React | TS path mapping | http | Validate fields | 3 |
| 098 | Image batch tool | Vue | Vite asset URL | http | Read sprite | 1 |
| 099 | Panel designer | React | Tailwind + PostCSS | http | Capture grid | 16 |
| 100 | Meeting minutes | Vue | Vue async component | http | Mark attendees | 3 |
