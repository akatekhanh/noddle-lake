/** Navigation computed once per page by src/routeData.ts. */
interface NoddleNavSection {
  label: string;
  href: string;
  current: boolean;
}

interface NoddleNavCrumb {
  label: string;
  href?: string;
}

declare namespace App {
  interface Locals {
    noddleNav?: {
      sections: NoddleNavSection[];
      trail: NoddleNavCrumb[];
    };
  }
}
