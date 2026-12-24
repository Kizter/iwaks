import { useEffect, useRef, useState, type ReactNode } from "react";
import { X } from "@phosphor-icons/react";

/** Slightly longer than the exit transition in App.css, so it can finish. */
const EXIT_MS = 220;

/**
 * A panel above the player bar (issue #37). Not modal: the page behind it stays
 * usable. It stays mounted while it leaves, and the movement is a CSS
 * transition, so reopening halfway turns it around instead of restarting it.
 */
export function Panel({
  open,
  title,
  className,
  onClose,
  children,
}: {
  open: boolean;
  title: string;
  className: string;
  onClose: () => void;
  children: ReactNode;
}) {
  const [mounted, setMounted] = useState(open);
  if (open && !mounted) setMounted(true);
  const ref = useRef<HTMLElement>(null);

  useEffect(() => {
    if (open) {
      ref.current?.focus({ preventScroll: true });
      return;
    }
    const t = setTimeout(() => setMounted(false), EXIT_MS);
    return () => clearTimeout(t);
  }, [open]);

  if (!open && !mounted) return null;
  return (
    <section
      ref={ref}
      className={`panel ${className}`}
      role="dialog"
      aria-label={title}
      tabIndex={-1}
      data-open={open}
      inert={!open}
    >
      <header className="panel-head">
        <h2>{title}</h2>
        <button type="button" className="icon-btn" aria-label={`Close ${title}`} onClick={onClose}>
          <X size={16} aria-hidden="true" />
        </button>
      </header>
      {children}
    </section>
  );
}
