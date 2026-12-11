// next/link for component tests: a plain anchor that navigates through the
// navigation mock.
import type { AnchorHTMLAttributes, ReactNode } from "react";
import { testRouter } from "./navigation-mock";

type Props = AnchorHTMLAttributes<HTMLAnchorElement> & { href: string; children?: ReactNode };

export default function Link({ href, onClick, children, ...rest }: Props) {
  return (
    <a
      href={href}
      onClick={(event) => {
        onClick?.(event);
        event.preventDefault();
        testRouter.go(href, "push");
      }}
      {...rest}
    >
      {children}
    </a>
  );
}
