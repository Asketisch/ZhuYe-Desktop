// 将 Vitest 的逐用例结果转换为发布门禁格式；缺失或异常结果不可冒充通过。
import { readFileSync } from 'node:fs';

const report = JSON.parse(readFileSync(process.argv[2], 'utf8'));
const cases = report.testResults?.flatMap((file) => file.assertionResults ?? []);
if (!Array.isArray(cases) || cases.length === 0 || cases.length !== report.numTotalTests) {
  throw new Error('窗口测试结果为空或数量不一致');
}
const statuses = { passed: 'PASS', failed: 'FAIL', skipped: 'SKIP', pending: 'SKIP', todo: 'SKIP' };
for (const item of cases) {
  const status = statuses[item.status];
  if (!status || typeof item.fullName !== 'string' || !item.fullName) {
    throw new Error(`未知窗口测试状态: ${item.status}`);
  }
  const name = item.fullName.replace(/[\t\r\n]/g, ' ');
  const reason = status === 'SKIP' ? '\tVitest 标记为未执行' : '';
  process.stdout.write(`${status}\t窗口场景: ${name}${reason}\n`);
}
