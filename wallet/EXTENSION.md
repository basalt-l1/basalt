# Basalt 钱包 · 浏览器扩展

从 `src/app.html` 单文件模板自动生成。**不要手改 `ext/` 里的文件**，改模板后跑 `node build.mjs` 重新生成。

```
node build.mjs            # 同时产出 index.html（网页版）和 ext/（扩展）
```

## 一、本地加载（开发/自用）

1. 打开 `chrome://extensions/`
2. 右上角打开「开发者模式」
3. 点「加载已解压的扩展程序」，选这个 `ext/` 目录
4. 工具栏出现 Basalt 图标，点开即是钱包

> **注意**：Chrome 137 起已移除 `--load-extension` 命令行参数（静默忽略、不报错），
> 所以只能用上面这种手动加载的方式，无法脚本化。本机是 Chrome 158，实测确认。

## 二、上传 Chrome 应用商店

1. 用 `basalt-wallet-ext.zip`（已打好，`manifest.json` 在压缩包根目录）
2. 到 [Chrome Web Store 开发者后台](https://chrome.google.com/webstore/devconsole) 注册
   —— 一次性 **5 美元**开发者注册费
3. 新建条目 → 上传 zip → 填商店信息

### 审核会卡的点（提前准备）

| 项目 | 要求 | 当前状态 |
|---|---|---|
| `manifest_version` | 必须是 3 | ✅ 3 |
| 内联脚本 | 禁止 | ✅ 已拆成 `app.js` / `app.css` |
| 远程代码 | 禁止 | ✅ wasm 内嵌 base64，无远程加载 |
| CSP | 需允许 wasm | ✅ `script-src 'self' 'wasm-unsafe-eval'` |
| 图标 | 16/32/48/128 | ✅ 四档齐全，真实 PNG |
| `eval` / `new Function` | 禁止 | ✅ 无 |
| 权限说明 | 每个权限要写理由 | 见下 |
| 隐私政策 | 涉及密钥存储时必填 | 需自己写一页 |
| 截图 | 至少 1 张 1280×800 | 待补 |

**权限理由**（后台会逐个问）：
- `host_permissions: http://127.0.0.1/*, http://localhost/*`
  → 「连接用户自己运行的 Basalt 节点读取链上余额，默认本地开发节点」
- `optional_host_permissions: http://*/*, https://*/*`
  → 「用户可自行指定主网 RPC 地址；此项为可选权限，仅在用户主动修改节点地址时请求」

> 上线主网后，如果 RPC 是 `https://rpc.basaltpq.com` 这类域名，建议把它直接写进
> `host_permissions`，减少一次运行时授权弹窗，审核也更容易过。

## 三、已知行为（不是 bug）

1. **每次打开 popup 都要解锁**：popup 关闭即销毁 JS 上下文，助记词只存在内存里。
   这是刻意的安全设计——密钥不常驻。
2. **未解锁时不连节点**：首页显示「本地模式」，避免未解锁就把地址发给 RPC。
3. **资产 ID 目前由用户自选**：`NextAssetId` 的顺序分配需要两处配合——
   genesis 的 `next_asset_id: Some(1)` **和** `Config::CallbackHandle =
   AutoIncAssetId<Runtime>`（只配前者会导致「只能创建 id=1，第二个起全部
   BadAssetId」）。两处都已在源码里改好，但**当前运行的节点二进制是改动前
   编译的**，所以链上 `NextAssetId` 仍是 `None`，`create` 不约束 ID。
   钱包已兼容：从 1 往上扫，连续 3 个不存在就停，并用 `dryRun` 预演把
   「ID 已占用」在提交前就报出来。重编节点后自动变成顺序分配。

## 四、文件说明

```
ext/
├── manifest.json    MV3 清单
├── popup.html       弹窗结构（无内联脚本）
├── app.js           全部逻辑 + 内嵌 wasm（357 KB）
├── app.css          样式
└── icons/           16/32/48/128 图标
```
