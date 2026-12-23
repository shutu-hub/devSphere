export const momentsKeys = {
  all: ['moments'] as const,
  feed: (viewerId: string) => ['moments', 'feed', viewerId] as const,
  feedAll: ['moments', 'feed'] as const,
  userMoments: (userId: string) => ['moments', 'user', userId] as const,
  userMomentsAll: ['moments', 'user'] as const,
  moment: (momentId: string) => ['moments', 'moment', momentId] as const,
  momentAll: ['moments', 'moment'] as const,
  comments: (momentId: string) => ['moments', 'comments', momentId] as const,
  repliesPrefix: (momentId: string) => ['moments', 'replies', momentId] as const,
  replies: (momentId: string, rootCommentId: string) =>
    ['moments', 'replies', momentId, rootCommentId] as const,
  likes: (momentId: string) => ['moments', 'likes', momentId] as const,
  privacy: (targetUserId: string) => ['moments', 'privacy', targetUserId] as const,
  cover: (userId: string) => ['moments', 'cover', userId] as const,
};
