import type { ShellVariant } from '../../shared/contracts'

export interface ShellVariantConfig {
  variant: ShellVariant
  navWidth: number
  navMode: 'icons' | 'labeled' | 'rail'
  brandLabel: string
  agentLabel: string
  contentMaxWidth: string | null
}

/**
 * Shared desktop shell: compact vertical icon rail across all main pages.
 * Width is driven by `--ds-nav-width` so it can shrink at smaller breakpoints;
 * `navWidth` stays as the design baseline (and for icon-hit sizing).
 */
const APP_RAIL_NAV = {
  navWidth: 88,
  navMode: 'icons' as const,
  brandLabel: 'DevSphere',
  agentLabel: '我的 Agent'
}

export const SHELL_VARIANT_CONFIG: Record<ShellVariant, ShellVariantConfig> = {
  'im-v5': {
    variant: 'im-v5',
    ...APP_RAIL_NAV,
    contentMaxWidth: null
  },
  'contacts-v1': {
    variant: 'contacts-v1',
    ...APP_RAIL_NAV,
    contentMaxWidth: null
  },
  'discovery-v9': {
    variant: 'discovery-v9',
    ...APP_RAIL_NAV,
    contentMaxWidth: null
  },
  'profile-v7': {
    variant: 'profile-v7',
    ...APP_RAIL_NAV,
    contentMaxWidth: '1120px'
  },
  'host-v7': {
    variant: 'host-v7',
    ...APP_RAIL_NAV,
    contentMaxWidth: '1120px'
  },
  'experience-v6': {
    variant: 'experience-v6',
    ...APP_RAIL_NAV,
    contentMaxWidth: '1280px'
  },
  'agent-v13': {
    variant: 'agent-v13',
    ...APP_RAIL_NAV,
    contentMaxWidth: null
  },
  'activity-v10': {
    variant: 'activity-v10',
    ...APP_RAIL_NAV,
    contentMaxWidth: null
  },
  'schedule-v14': {
    variant: 'schedule-v14',
    ...APP_RAIL_NAV,
    contentMaxWidth: null
  }
}

export function getShellConfig(variant: ShellVariant | undefined): ShellVariantConfig {
  return SHELL_VARIANT_CONFIG[variant ?? 'im-v5']
}
