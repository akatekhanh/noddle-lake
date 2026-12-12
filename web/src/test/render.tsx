import * as Tooltip from "@radix-ui/react-tooltip";
import { QueryClientProvider } from "@tanstack/react-query";
import { render } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ReactElement, ReactNode } from "react";
import { ToastProvider } from "@/components/kit";
import { WorkspaceRouteProvider, type WorkspaceRef } from "@/consoles/workspace/workspace-context";
import { makeQueryClient } from "@/lib/api/query-client";
import { SessionProvider } from "@/lib/session/session-context";
import { TEST_WORKSPACE } from "./msw/fake-db";
import { setTestUrl } from "./navigation-mock";

type Options = {
  url?: string;
  params?: Record<string, string>;
  principal?: string;
  /** Account of the session (null: the dev bootstrap account). */
  account?: string | null;
  /** Workspace of the route; null renders outside the workspace console. */
  workspace?: WorkspaceRef | null;
  onUnauthenticated?: () => void;
};

/** Renders a console component with the real providers, a fresh query cache and a test URL. */
export function renderWithProviders(ui: ReactElement, options: Options = {}) {
  setTestUrl(options.url ?? "/w/default/catalog", options.params);
  const client = makeQueryClient(options.onUnauthenticated ?? (() => undefined));
  client.setDefaultOptions({ queries: { ...client.getDefaultOptions().queries, retry: false } });
  const workspace = options.workspace === undefined ? TEST_WORKSPACE : options.workspace;
  const route = (node: ReactNode) => (workspace ? <WorkspaceRouteProvider workspace={workspace}>{node}</WorkspaceRouteProvider> : node);
  const user = userEvent.setup();
  const result = render(
    <QueryClientProvider client={client}>
      <ToastProvider>
        <SessionProvider session={{ principal: options.principal ?? "ann", account: options.account ?? null }}>
          <Tooltip.Provider>{route(ui)}</Tooltip.Provider>
        </SessionProvider>
      </ToastProvider>
    </QueryClientProvider>,
  );
  return { ...result, user, client };
}
