/** Test re-exports. Runtime code imports from src/platform/imFixtureData. */
export {
  FIXTURE_SELF,
  FIXTURE_ROOM_FRONTEND,
  FIXTURE_CONVERSATIONS,
  FIXTURE_MESSAGES_FRONTEND,
  FIXTURE_FRIENDS,
  FIXTURE_GROUP_DETAIL,
  FIXTURE_GROUP_MEMBERS,
  FIXTURE_NOTICES,
  FIXTURE_TOPIC
} from '../../src/platform/imFixtureData'

export {
  FIXTURE_DISCOVERY_PEOPLE,
  FIXTURE_EXPERIENCES,
  FIXTURE_HOST_REPLIES,
  FIXTURE_PUBLIC_PROFILES,
  resetSocialFixtures
} from './social-data'

export {
  FIXTURE_THREADS,
  FIXTURE_DRAFTS,
  FIXTURE_MESSAGES,
  FIXTURE_SUGGESTION,
  FIXTURE_AUTHORIZATIONS,
  resetAgentFixtures
} from '../../src/features/agent/fixtureData'

export {
  FIXTURE_ACTIVITIES,
  resetActivityFixtures
} from '../../src/features/activity/fixtureData'

export { resetAgentServiceState } from '../../src/services/agentService'
export { resetActivityServiceState } from '../../src/services/activityService'
