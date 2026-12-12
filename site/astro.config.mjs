// Noddle Lake docs (ADR-022). Layout follows contracts/architecture.yaml#docs_site;
// colors follow #ui (P-UI-01); reference pages are generated (P-DOCS-01).
import { defineConfig } from 'astro/config';
import starlight from '@astrojs/starlight';
import { sidebarFromContract } from './src/lib/nav.mjs';

export default defineConfig({
  // Code blocks stay monochrome: syntax themes would bring colors outside ui.palette.
  markdown: { syntaxHighlight: false },
  integrations: [
    starlight({
      title: 'Noddle Lake',
      // Product mark (P-UI-01): tile, lake glyph, ember dot; same drawing as public/favicon.svg.
      logo: { src: './src/assets/logo.svg' },
      description:
        'Documentation for Noddle Lake, a unified data and governance platform with a Unity Catalog-compatible metastore.',
      lastUpdated: true,
      pagefind: true,
      expressiveCode: false,
      credits: false,
      customCss: ['./src/styles/theme.css'],
      routeMiddleware: './src/routeData.ts',
      tableOfContents: { minHeadingLevel: 2, maxHeadingLevel: 3 },
      sidebar: sidebarFromContract(),
      components: {
        Header: './src/components/Header.astro',
        Sidebar: './src/components/Sidebar.astro',
        PageTitle: './src/components/PageTitle.astro',
        LastUpdated: './src/components/Empty.astro',
        ThemeProvider: './src/components/LightTheme.astro',
        ThemeSelect: './src/components/Empty.astro',
      },
    }),
  ],
});
