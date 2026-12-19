// The console UI kit (architecture.yaml web_app.kit, conventions.md UI
// principles). Every page is built from these; no one-off styling, and no
// colour outside the generated palette tokens (P-UI-01). Density tokens
// (text-body, caps, num, ident, h-control...) live in src/app/globals.css.
export { Avatar, initials, PrincipalChip, type PrincipalKind } from "./avatar";
export { Breadcrumbs, type Crumb } from "./breadcrumbs";
export { Button, type ButtonVariant, type ButtonSize } from "./button";
export { Card } from "./card";
export { Checkbox } from "./checkbox";
export { Combobox } from "./combobox";
export { Chip } from "./chip";
export { cn } from "./cn";
export { ConfirmDialog } from "./confirm-dialog";
export { CopyButton } from "./copy-button";
export { DataTable } from "./data-table/data-table";
export type { Column, SortState, TableDensity, TableSelection } from "./data-table/types";
export { Dialog } from "./dialog";
export { EmptyState, type EmptyKind } from "./empty-state";
export { ErrorBanner } from "./error-banner";
export { Field } from "./field";
export { FilterChips, type FilterOption } from "./filter-chips";
export { IconTile, InitialsTile, isIconComponent, renderIcon, tileInitials, type IconLike, type IconTileSize, type IconTileTone } from "./icon-tile";
export { Identifier, InlineCode } from "./identifier";
export { Input, controlClass, compactControlClass, controlBaseClass, focusRingClass } from "./input";
export { Kbd, useIsApple } from "./kbd";
export { FactsStrip, KeyValueList, type KeyValue } from "./key-value";
export { MenuButton, type MenuAction } from "./menu-button";
export { PageHeader } from "./page-header";
export { ProgressBar, UsageMeter } from "./progress";
export { SegmentedControl, type SegmentOption } from "./segmented-control";
export { Select, type SelectOption } from "./select";
export { Skeleton, SkeletonRows, SkeletonText } from "./skeleton";
export { SlideOver } from "./slide-over";
export { Sparkline } from "./sparkline";
export { SplitPane } from "./split-pane";
export { StatTile } from "./stat-tile";
export { StatusIcon, StatusPill } from "./status-pill";
export { MiniStatusStrip, type StripItem } from "./status-strip";
export { normalizeStatus, STATUS, type CanonicalStatus } from "./status";
export { Tabs, TabPanel, type TabItem } from "./tabs";
export { Textarea } from "./textarea";
export { ToastProvider, useToast, type ToastInput } from "./toast";
export { Toolbar } from "./toolbar";
export { Tooltip, TooltipProvider } from "./tooltip";
// Console shell building blocks (shared by the platform, account and workspace consoles).
export { AreaPlaceholder } from "./shell/area-placeholder";
export { BrandMark } from "./shell/brand-mark";
export { CommandPalette, useCommandPalette, type CommandItem } from "./shell/command-palette";
export { CommandSearchContext, useCommandSearch, type CommandSearchSource, type RemoteResults } from "./shell/command-search";
export { LakeMark } from "./shell/lake-mark";
export { ConsoleFrame } from "./shell/console-frame";
export { ConsoleSwitcher } from "./shell/console-switcher";
export { PageBody } from "./shell/page-body";
export { clearRecent, recordRecent, useConsoleRecent, useRecentItems, useRecordRecent, type RecentItem } from "./shell/recent-items";
export { UserMenu } from "./shell/user-menu";
export { usePersistentValue } from "./shell/use-persistent-value";
export { isActiveHref, navItems, type ConsoleArea, type NavItem, type SwitchTarget } from "./shell/types";
