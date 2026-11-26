/**
 * The shell's slot for a page-level notice, rendered directly under a screen's page header.
 *
 * A notice belongs to the shell (the connected model), but it has to sit in the page's own flow:
 * below the title and subtitle, above the first panel. Screens render their header themselves, so
 * the shell passes one element through this slot and `PageHeader` places it right after `</header>`.
 * A screen test that renders a header without the shell gets `null` and keeps its own layout.
 */

import { createContext, useContext, type ReactNode } from "react";

const PageNoticeContext = createContext<ReactNode>(null);

export function PageNoticeProvider({
  notice,
  children,
}: {
  notice: ReactNode;
  children: ReactNode;
}) {
  return <PageNoticeContext.Provider value={notice}>{children}</PageNoticeContext.Provider>;
}

export function usePageNotice(): ReactNode {
  return useContext(PageNoticeContext);
}
