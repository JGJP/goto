export function helper(): number {
  return 1;
}

helper(); // GOTO: user payload
// GOTO[0]: ordered
export const answer = helper(); // GOTO: lonely
export const again = helper();
