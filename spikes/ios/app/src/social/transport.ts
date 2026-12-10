/**
 * How the social layer reaches the server: the account's API and its realtime channel. The web preview
 * swaps this file for transport.web.ts, which answers from a mock (src/dev/mock/social.ts).
 */
export { api as request, currentUser as socialUser, useAccount as useSocialUser } from '../api/client';
export { openSocket } from './socket';
