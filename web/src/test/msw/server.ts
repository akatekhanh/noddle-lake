import { setupServer } from "msw/node";
import { fakeAccountHandlers } from "./fake-account";
import { fakeAiHandlers } from "./fake-ai";
import { fakeAuditHandlers } from "./fake-audit";
import { fakeBillingHandlers } from "./fake-billing";
import { fakeComputeHandlers } from "./fake-compute";
import { fakeEffectiveHandlers } from "./fake-effective";
import { fakeGatewayHandlers } from "./fake-gateway";
import { fakeIdentityHandlers } from "./fake-identity";
import { fakeJobHandlers } from "./fake-jobs";
import { fakeMetastoreHandlers } from "./fake-metastore";
import { fakeMetastoreInfoHandlers } from "./fake-metastores";
import { fakeInsightsHandlers } from "./fake-insights";
import { fakeOltpDailyHandlers, fakeOltpHandlers } from "./fake-oltp";
import { fakePermissionHandlers } from "./fake-permissions";
import { fakePlatformOpsHandlers } from "./fake-platform-ops";
import { fakeServingHandlers } from "./fake-serving";
import { fakeSettingsHandlers } from "./fake-settings";
import { fakeTenancyHandlers } from "./fake-tenancy";
import { fakeUcObjectHandlers } from "./fake-uc-objects";
import { fakeWarehouseHandlers } from "./fake-warehouse";
import { fakeWorkflowHandlers } from "./fake-workflows";

export const server = setupServer(
  ...fakeMetastoreHandlers,
  ...fakeAccountHandlers,
  ...fakeAuditHandlers,
  ...fakeEffectiveHandlers,
  ...fakeOltpHandlers,
  ...fakeJobHandlers,
  ...fakeServingHandlers,
  ...fakeGatewayHandlers,
  ...fakeTenancyHandlers,
  ...fakeMetastoreInfoHandlers,
  // Before fakeComputeHandlers: seeded health (with samples) wins, the rest falls through.
  ...fakeInsightsHandlers,
  ...fakeComputeHandlers,
  ...fakeWorkflowHandlers,
  ...fakeWarehouseHandlers,
  ...fakeOltpDailyHandlers,
  // Phase 9: UC objects and external data, identities, the permissions API, workspace settings.
  ...fakeUcObjectHandlers,
  ...fakeIdentityHandlers,
  ...fakePermissionHandlers,
  ...fakeSettingsHandlers,
  // Phase 10: the AI platform on the metastore and the AI gateway.
  ...fakeAiHandlers,
  // Phase 11: platform operations (notices, usage, support access, closure).
  ...fakePlatformOpsHandlers,
  // ADR-034: billing (price books, invoices, credits, budgets).
  ...fakeBillingHandlers,
);
