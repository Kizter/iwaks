/** Stands in for a menu whose page is a later v1.3.0 item (#38, #45, #47). */
const PAGES = {
  home: { title: "Home", text: "Your last played and recently added music will be here." },
  repo: { title: "Repo", text: "This is where you will add extension repos." },
  search: { title: "Search", text: "This is where you will search your library and extensions." },
};

export type ComingSoonPage = keyof typeof PAGES;

export function ComingSoon({ page }: { page: ComingSoonPage }) {
  const { title, text } = PAGES[page];
  return (
    <>
      <div className="toolbar">
        <div className="toolbar-title">
          <h1>{title}</h1>
        </div>
      </div>
      <div className="empty">
        <h2>Not ready yet</h2>
        <p>{text}</p>
      </div>
    </>
  );
}
