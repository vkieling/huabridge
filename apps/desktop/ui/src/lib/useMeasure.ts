/** A width measured from a container, for charts drawn in SVG at their real pixel size. */

import { useEffect, useRef, useState } from "react";
import type { RefObject } from "react";

export function useMeasure<T extends HTMLElement>(): [RefObject<T | null>, number] {
  const ref = useRef<T | null>(null);
  const [width, setWidth] = useState(0);

  useEffect(() => {
    const element = ref.current;
    if (!element) return;
    const observer = new ResizeObserver((entries) => {
      const entry = entries[0];
      if (entry) setWidth(Math.max(0, Math.round(entry.contentRect.width)));
    });
    observer.observe(element);
    setWidth(Math.max(0, Math.round(element.getBoundingClientRect().width)));
    return () => observer.disconnect();
  }, []);

  return [ref, width];
}
