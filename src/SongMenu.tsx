import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { Icon } from "@phosphor-icons/react";

export interface MenuItem {
  label: string;
  icon: Icon;
  danger?: boolean;
  run: () => void;
}

/** What can be done with one song, next to where it was asked for. */
export function SongMenu({
  title,
  x,
  y,
  items,
  onClose,
}: {
  title: string;
  x: number;
  y: number;
  items: MenuItem[];
  onClose: () => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const [at, setAt] = useState({ left: x, top: y });

  // Kept inside the window, whatever its size turns out to be.
  useLayoutEffect(() => {
    const { offsetWidth, offsetHeight } = ref.current!;
    setAt({
      left: Math.max(8, Math.min(x, window.innerWidth - offsetWidth - 8)),
      top: Math.max(8, Math.min(y, window.innerHeight - offsetHeight - 8)),
    });
  }, [x, y]);

  const opener = useRef<HTMLElement | null>(null);
  useEffect(() => {
    opener.current ??= document.activeElement as HTMLElement | null;
    ref.current?.querySelector("button")?.focus();
    return () => {
      if (document.activeElement === document.body) opener.current?.focus();
    };
  }, []);

  useEffect(() => {
    const outside = (e: Event) => {
      if (!ref.current?.contains(e.target as Node)) onClose();
    };
    window.addEventListener("pointerdown", outside, true);
    window.addEventListener("wheel", outside, true);
    window.addEventListener("blur", onClose);
    return () => {
      window.removeEventListener("pointerdown", outside, true);
      window.removeEventListener("wheel", outside, true);
      window.removeEventListener("blur", onClose);
    };
  }, [onClose]);

  const move = (step: number) => {
    const buttons = [...ref.current!.querySelectorAll("button")];
    const now = buttons.indexOf(document.activeElement as HTMLButtonElement);
    buttons[(now + step + buttons.length) % buttons.length].focus();
  };

  return (
    <div
      ref={ref}
      className="song-menu"
      role="menu"
      aria-label={title}
      style={at}
      onKeyDown={(e) => {
        // Not for the player's shortcuts.
        e.stopPropagation();
        if (e.key === "Escape" || e.key === "Tab") onClose();
        else if (e.key === "ArrowDown") move(1);
        else if (e.key === "ArrowUp") move(-1);
        else if (e.key === "Home" || e.key === "End") {
          const buttons = ref.current!.querySelectorAll("button");
          buttons[e.key === "Home" ? 0 : buttons.length - 1].focus();
        }
        else return;
        e.preventDefault();
      }}
    >
      {items.map(({ label, icon: ItemIcon, danger, run }) => (
        <button
          key={label}
          type="button"
          role="menuitem"
          className={danger ? "danger" : undefined}
          onClick={() => {
            // Back first: a dialog returns the focus to whatever had it.
            opener.current?.focus({ preventScroll: true });
            onClose();
            run();
          }}
        >
          <ItemIcon size={17} aria-hidden="true" />
          {label}
        </button>
      ))}
    </div>
  );
}
