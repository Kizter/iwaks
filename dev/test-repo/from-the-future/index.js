// Finds one made-up song, to try the Repo page without a real source.
function search({ query }) {
  const searches = Number(storage.get("searches")) + 1;
  storage.set("searches", searches);
  return { items: [{ id: "1", title: query, artist: `Search ${searches}` }], nextPage: null };
}
