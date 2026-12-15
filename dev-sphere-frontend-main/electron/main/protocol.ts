import { protocol } from 'electron'
import { logger } from './logger'

let registered = false

/**
 * Phase A: register privileged scheme placeholder for later app:// media.
 * Full local asset protocol mapping arrives with file/media work.
 */
export function registerAppProtocol(): void {
  if (registered) return
  protocol.registerSchemesAsPrivileged([
    {
      scheme: 'app',
      privileges: {
        standard: true,
        secure: true,
        supportFetchAPI: true,
        corsEnabled: true
      }
    }
  ])
  registered = true
  logger.info('Registered privileged app:// scheme')
}
