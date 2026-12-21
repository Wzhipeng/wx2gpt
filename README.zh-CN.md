# wx2gpt

[English](README.md) · **简体中文**

用微信和 Mac 上的 Codex 聊天。出门在外，也能接着聊刚才的项目、查进度、看结果。

只要 Mac 联网、没有休眠，锁屏或熄屏后也能用。无需安装 OpenClaw 或 Mac 版微信。

## 安装

**v0.9.5 · Apple 芯片 Mac · macOS 13 及以上**

1. 把 ChatGPT 安装到「应用程序」，登录 Codex。请使用内置 Codex 命令行工具的版本。
2. 确认你的微信账号支持 ClawBot。
3. 安装 Apple 命令行工具（`xcode-select --install`）和 [Rust 1.88+](https://rustup.rs/)。

在终端运行以下命令。wx2gpt 自动打开后，就可以关掉终端了。

```sh
git clone https://github.com/Wzhipeng/wx2gpt.git && cd wx2gpt && ./install.sh
```

## 扫码，发第一条消息

> **绑定前请留意权限。** 默认选中「整台 Mac」。任何能使用你微信账号的人，都能让 Codex 以你的 Mac 账号权限执行命令、读写文件，无需再次确认。只想聊天，可以选「只读」。

1. 看到「Codex 已就绪」后，点「绑定微信」。
2. 用自己的微信扫码，在手机上确认。
3. 回到 Mac，选择[默认聊天权限](docs/usage/desktop.md#routes)，点「确认绑定」。
4. 看到「已连接」后，在微信里给 ClawBot 发一句 `只回复 OK`。

## 接着聊已有项目

**在 Mac 上**，打开「会话」。选「添加会话」可以只共享一条会话。选「共享项目」则会共享该项目下现有和以后新建的会话。

- **想在微信里看到回答？** 把「微信收到」改成「过滤后的文字」。默认只返回状态，任务仍会按原会话的权限执行。
- 点「核对授权」，检查目录和期限，再确认。授权默认永久有效。

**在微信里**，发 `切换`，按编号选会话。如果先选了项目，再从列表里选一条会话。看到会话名，就可以接着问「刚才哪些测试没通过？」

| 想做什么 | 发给 ClawBot |
| --- | --- |
| 换个会话或项目 | `切换` |
| 按名称查找 | `切到 支付` |
| 确认下一条消息会发到哪里 | `状态` |
| 查看任务进度 | `任务` |
| 在当前项目新建只读会话 | `新建` |
| 回到默认聊天 | `退出` |

## 常见问题

- **能看到我的其他微信聊天吗？** 不能。机器人只处理你单独发给它的文字消息。
- **关掉窗口还能用吗？** 可以。wx2gpt 会留在菜单栏，按 ⌘Q 可退出。
- **微信没回复怎么办？** 确认 Mac 上显示「已连接」，且没有其他程序在使用同一个机器人。单独发 `菜单` 试试，不要引用旧消息。
- **怎么更新？** 退出 wx2gpt，在项目目录运行 `git pull --ff-only && ./install.sh`。安装遇到问题，运行 `./install.sh --check` 检查环境。

[桌面版指南](docs/usage/desktop.md) · [微信指令](docs/usage/commands.md) · [用脚本推送告警](docs/usage/notifications.md) · [接入 Dot（实验性，需配置云端）](docs/usage/dot.md) · [安全说明](docs/security.md)

[构建](README.md#build) · [命令行](docs/usage/cli.md) · [分享文件](docs/usage/share.md) · [代码结构](docs/architecture.md) · [发布指南](docs/usage/distribution.md) · [私下报告安全问题](SECURITY.md)

源码已公开，暂未授予开源许可。
