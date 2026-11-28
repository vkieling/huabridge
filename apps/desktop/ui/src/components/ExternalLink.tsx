/**
 * An external link that opens in the system browser.
 *
 * The desktop window only shows the app bundle; the Tauri navigation guard denies any other
 * origin. This component calls the `open_external_url` command instead of letting the anchor
 * navigate, so clicking an OpenStreetMap or Huawei Cloud link never replaces the app with a web
 * page. It keeps a real `href` so the link is still identifiable and keyboard-activatable.
 */

import type { AnchorHTMLAttributes, MouseEvent, ReactNode } from "react";

import { dataSource } from "../data";

export interface ExternalLinkProps
  extends Omit<AnchorHTMLAttributes<HTMLAnchorElement>, "href" | "target" | "rel"> {
  href: string;
  children: ReactNode;
}

export function ExternalLink({ href, children, onClick, ...rest }: ExternalLinkProps) {
  function handleClick(event: MouseEvent<HTMLAnchorElement>) {
    event.preventDefault();
    onClick?.(event);
    if (event.defaultPrevented) void dataSource.openExternal(href);
  }

  return (
    <a {...rest} href={href} rel="noopener noreferrer" onClick={handleClick}>
      {children}
    </a>
  );
}
