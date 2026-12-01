# providers/ —— 内置第一方 LLM 提供方图标

模型组页（GroupNav / GroupDetail / 凭据行）的厂商图标资产，**离线可用**
（取代早期 models.dev 在线拉取）。

## 来源与许可

图标为 [lobehub/icons](https://github.com/lobehub/icons)（MIT License）子集的本地转拷
（经一个 MIT 开源网关项目的 assets 目录中转）。各商标图形的著作权归各自厂商所有，此处仅作识别用途。

## 约定

- 文件名 = 图标 key（`providerIcon.ts` 的 `PROVIDER_ICONS` 表登记）；
- `-color` 后缀 = 品牌彩色版（`<img>` 直出）；无后缀 = 单色版
  （CSS mask 跟随主题色，避免暗色主题下黑块）；
- 新增图标：拷贝 SVG 进本目录 + 在 `PROVIDER_ICONS` 表登记
  （`src/logic/harness/settings/config/providerIcon.ts`）。
