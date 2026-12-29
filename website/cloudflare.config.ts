export default {
  name: "buddy-companion",
  main: "src/worker.js",
  compatibility_date: "2026-11-01",
  assets: {
    directory: "./public",
    binding: "ASSETS",
  },
  kv_namespaces: [
    {
      binding: "BUDDY_DIR",
      id: "a1b38bf33ae647ac85fad0a4ae793124",
    },
  ],
};
