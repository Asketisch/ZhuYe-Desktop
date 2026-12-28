/** 统计源码物理行数，不将末尾换行符计为额外空行。 */
export function countLines(source) {
  if (source.length === 0) return 0;
  return source.split('\n').length - Number(source.endsWith('\n'));
}
