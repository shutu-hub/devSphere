import { MomentsApiError } from '../../shared/api/moments';

export function momentsErrorText(error: unknown): string {
  if (error instanceof MomentsApiError) return error.message;
  if (error instanceof Error && error.message) return error.message;
  return '操作失败，请重试。';
}

export function momentsErrorCode(error: unknown): string {
  return error instanceof MomentsApiError ? error.code : '';
}
