import { useLayoutEffect, useRef, type ReactNode } from "react";
import { useBusy } from "./busy";

/**
 * A modal dialog on the browser's own `<dialog>`, which keeps the focus inside,
 * closes on Escape and gives the focus back afterwards.
 */
export function Dialog({
  title,
  onClose,
  closedby,
  className,
  children,
}: {
  title: string;
  onClose: () => void;
  /** "any" also closes it with a click beside it. */
  closedby?: "any";
  className?: string;
  children: ReactNode;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  useBusy(true);

  // A layout effect, because its cleanup still finds the dialog in the page;
  // the focus goes back only when closing it there.
  useLayoutEffect(() => {
    const dialog = ref.current!;
    dialog.showModal();
    return () => dialog.close();
  }, []);

  return (
    <dialog
      ref={ref}
      className={className ? `dialog ${className}` : "dialog"}
      aria-labelledby="dialog-title"
      closedby={closedby}
      onCancel={(e) => {
        // The owner decides; closing happens when it stops rendering this.
        e.preventDefault();
        onClose();
      }}
      // The browser can also close it without asking first. The owner still
      // decides, so it comes back if it has to stay.
      onClose={() => {
        // The event comes late: it may have been opened again since.
        if (!ref.current || ref.current.open) return;
        onClose();
        requestAnimationFrame(() => {
          if (ref.current && !ref.current.open) ref.current.showModal();
        });
      }}
      // Keep the player's shortcuts out of the dialog.
      onKeyDown={(e) => e.stopPropagation()}
    >
      <h2 id="dialog-title">{title}</h2>
      {children}
    </dialog>
  );
}
