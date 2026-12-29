import { useLayoutEffect, useRef, useState } from "react";

/** CSS pixels per second. */
const SPEED = 30;
/** Between the end of the text and its next start; also in `mini.css`. */
const GAP = 48;

/** One line of text that scrolls when it is too long, unless motion is unwanted. */
export function Marquee({ text, running }: { text: string; running: boolean }) {
  const box = useRef<HTMLSpanElement>(null);
  const copy = useRef<HTMLSpanElement>(null);
  /** Width of the text when it does not fit. */
  const [width, setWidth] = useState<number | null>(null);

  useLayoutEffect(() => {
    const measure = () => {
      // Not `scrollWidth`, which is 0 for text in a line.
      const needed = copy.current!.getBoundingClientRect().width;
      setWidth(needed > box.current!.getBoundingClientRect().width ? needed : null);
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(box.current!);
    return () => observer.disconnect();
  }, [text]);

  return (
    <span
      ref={box}
      className="marquee"
      data-moving={width !== null}
      data-running={running}
      title={width === null ? undefined : text}
    >
      <span
        className="marquee-track"
        // Starts over with every song.
        key={text}
        style={width === null ? undefined : { animationDuration: `${(width + GAP) / SPEED}s` }}
      >
        <span ref={copy} className="marquee-text">
          {text}
        </span>
        {width !== null && (
          <span className="marquee-text" aria-hidden="true">
            {text}
          </span>
        )}
      </span>
    </span>
  );
}
