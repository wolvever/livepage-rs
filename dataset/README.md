# 100 React and Vue apps

[Download the source ZIP](apps.zip) · [Generation prompt and 100 cases](PROMPT.md) · [Measured results](../bench/compat/results.csv)

Each of five rounds contains ten React and ten Vue applications. Every folder contains a frontend, Node backend, Vite configuration and package manifest. The ZIP includes one shared lockfile. No dependencies, build outputs or credentials are included. The apps use ports 47001 through 47100 on loopback. The benchmark assigns ephemeral ports instead.

Use Node 24 and npm. After extracting the archive, run the following in the extracted root.

```sh
npm ci --ignore-scripts
cd 001-shift-register
npm run dev
```

Open the printed URL. Press **Total hours**. The server returns **Saved 12!**. Use `npm run build` to write the frontend to `dist`. Keep the API running when testing built files.

To use LivePage on macOS or Linux, install once at the archive root as above. From an app folder, link the shared dependencies and run the backend.

```sh
ln -s ../node_modules node_modules
cp ../package-lock.json .
npm run api
```

In a second terminal in the same app folder, run one path at a time.

```sh
livepage dev --entry src/main.jsx -d
livepage preview --sandbox h1
livepage stop
livepage cache --vite
livepage dev --vite -d
livepage build --vite --outDir release
livepage stop
```

Use the entry listed in each app's `index.html`. Most React entries use `.tsx`, and Vue uses `.ts`. The first app uses `.jsx`. The generated apps share a small interaction pattern and a dependency set. They isolate integration features rather than modeling the size of large repositories.

To regenerate the archive and prompts from the repository root, install the dependencies in [the benchmark instructions](../bench/compat/README.md), then run `node bench/compat/dataset.mjs` with Python 3 on PATH. The generator writes sorted, fixed-date ZIP entries. The reference archive contains 833 files.
