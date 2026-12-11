// Build-time access to the contracts for components (P-DOCS-01: show the
// contract's data, never a hand-typed copy of it).
import { readContract } from './nav.mjs';

export type Placement = 'ours' | 'customer';
export type Mode = 'saas' | 'hybrid' | 'byoc';

export interface Component {
  id: string;
  plane: string;
  tech: string;
  does?: string;
  placement: Record<Mode, Placement>;
  hybrid_option?: string;
}

export interface Offering {
  id: Mode;
  text: string;
}

export function components(): Component[] {
  return readContract('architecture.yaml').components as Component[];
}

export function offerings(): Offering[] {
  return readContract('business-spec.yaml').offerings as Offering[];
}

export const MODE_LABELS: Record<Mode, string> = { saas: 'SaaS', hybrid: 'Hybrid', byoc: 'BYOC' };

export const PLACEMENT_LABELS: Record<Placement, string> = {
  ours: 'Our cloud account',
  customer: 'Your cloud account',
};
