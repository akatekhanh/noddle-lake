// The console UI kit (architecture.yaml web_app.kit, conventions.md UI
// principles). Every page is built from these; no one-off styling, and no
// colour outside the generated palette tokens (P-UI-01).
export { Button, type ButtonVariant, type ButtonSize } from "./button";
export { Card } from "./card";
export { Chip } from "./chip";
export { cn } from "./cn";
export { ConfirmDialog } from "./confirm-dialog";
export { DataTable } from "./data-table/data-table";
export type { Column, SortState } from "./data-table/types";
export { Dialog } from "./dialog";
export { EmptyState, type EmptyKind } from "./empty-state";
export { ErrorBanner } from "./error-banner";
export { Field } from "./field";
export { Input, controlClass } from "./input";
export { PageHeader } from "./page-header";
export { Select, type SelectOption } from "./select";
export { Skeleton } from "./skeleton";
export { SlideOver } from "./slide-over";
export { StatTile } from "./stat-tile";
export { StatusPill } from "./status-pill";
export { normalizeStatus, STATUS, type CanonicalStatus } from "./status";
export { Tabs, TabPanel, type TabItem } from "./tabs";
export { Textarea } from "./textarea";
export { ToastProvider, useToast, type ToastInput } from "./toast";
export { Toolbar } from "./toolbar";
// Console shell building blocks (shared by the account and workspace consoles).
export { AreaPlaceholder } from "./shell/area-placeholder";
export { BrandMark } from "./shell/brand-mark";
export { LakeMark } from "./shell/lake-mark";
export { ConsoleFrame } from "./shell/console-frame";
export { ConsoleSwitcher } from "./shell/console-switcher";
export { PageBody } from "./shell/page-body";
export { UserMenu } from "./shell/user-menu";
export { usePersistentValue } from "./shell/use-persistent-value";
export { isActiveHref, navItems, type ConsoleArea, type NavItem, type SwitchTarget } from "./shell/types";
