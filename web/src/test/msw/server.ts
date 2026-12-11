import { setupServer } from "msw/node";
import { fakeAccountHandlers } from "./fake-account";
import { fakeEffectiveHandlers } from "./fake-effective";
import { fakeGatewayHandlers } from "./fake-gateway";
import { fakeJobHandlers } from "./fake-jobs";
import { fakeMetastoreHandlers } from "./fake-metastore";
import { fakeOltpHandlers } from "./fake-oltp";
import { fakeServingHandlers } from "./fake-serving";

export const server = setupServer(
  ...fakeMetastoreHandlers,
  ...fakeAccountHandlers,
  ...fakeEffectiveHandlers,
  ...fakeOltpHandlers,
  ...fakeJobHandlers,
  ...fakeServingHandlers,
  ...fakeGatewayHandlers,
);
