/** The web preview's social server: a mock with made-up people (src/dev/mock/social.ts). */
import type * as Real from './transport';
import * as Mock from '../dev/mock/social';

const parity: typeof Real = { request: Mock.request, socialUser: Mock.socialUser, useSocialUser: Mock.useSocialUser, openSocket: Mock.openSocket };
void parity;

export { request, socialUser, useSocialUser, openSocket } from '../dev/mock/social';
