//! The interface preference is local to this Mac and independent of WeChat access.
use objc2::rc::Retained;
use objc2_foundation::{NSString, NSUserDefaults};

const ENGLISH: &str = "UseEnglishInterface";

pub(in crate::desktop::macos) fn english() -> bool {
    NSUserDefaults::standardUserDefaults().boolForKey(&NSString::from_str(ENGLISH))
}

pub(super) fn toggle() {
    NSUserDefaults::standardUserDefaults().setBool_forKey(!english(), &NSString::from_str(ENGLISH));
}

pub(super) fn switch_title() -> &'static str {
    if english() {
        "简体中文"
    } else {
        "English"
    }
}

/// Text written in both languages where it is used. Sheets keep each pair
/// together instead of adding to the lookup table below.
pub(in crate::desktop::macos) fn say<'a>(english_text: &'a str, chinese_text: &'a str) -> &'a str {
    if english() {
        english_text
    } else {
        chinese_text
    }
}

/// A list count: "Found 1 of 15" while searching, so hits are never read
/// as the total; otherwise "15 available".
pub(in crate::desktop::macos) fn hits(shown: usize, total: usize, searching: bool) -> String {
    match (searching, english()) {
        (false, true) => format!("{total} available"),
        (false, false) => format!("共 {total} 条"),
        (true, true) => format!("Found {shown} of {total}"),
        (true, false) => format!("找到 {shown} 条 / 共 {total} 条"),
    }
}

pub(super) fn ns(text: &str) -> Retained<NSString> {
    NSString::from_str(tr(text))
}

pub(super) fn tr(text: &str) -> &str {
    if english() {
        text
    } else {
        chinese(text)
    }
}

fn chinese(text: &str) -> &str {
    match text {
        "Before you leave" => "出门检查",
        "Run check" => "开始检查",
        "Check WeChat, Codex, shared access and power." => "检查微信、Codex、会话授权和供电。",
        "Checking this Mac…" => "正在检查本机…",
        "Automation" => "自动化",
        "Daily tasks" => "定时任务",
        "In WeChat, send shortcuts to manage daily runs in shared chats." => "在微信发「快捷」，管理每天自动运行的任务。",
        "Check for updates" => "检查更新",
        "Updates" => "版本更新",
        "Version" => "版本",
        "Checking for updates…" => "正在检查更新…",
        "Save commands or schedule daily work." => "保存常用指令或安排定时任务。",
        "Retrieve the last answer in a shared chat." => "取回当前共享会话上次的回答。",
        "Daily summary since launch." => "查看本次启动后的今日汇总。",
        "See progress and retrieve a shared chat’s answer." => "查看进度或按编号取回回答。",
        "Waiting for Keychain" => "等待读取钥匙串",
        "Check for a macOS prompt for wx2gpt. Enter your password only in the system dialog." => "请检查 macOS 是否弹出 wx2gpt 的钥匙串授权请求。密码只在系统弹窗中输入。",
        "Keychain unavailable" => "无法读取钥匙串",
        "Connection locked" => "连接被锁定",
        "Folder unavailable" => "项目目录不可用",
        "Unlock the login keychain and retry, or pair again." => "请解锁登录钥匙串后重试，或重新绑定。",
        "Quit any other gateway using this bot and check the desktop folder permissions." => "请退出占用此 Bot 的其他程序，并检查 ~/.wx2gpt/desktop 目录权限。",
        "Restore the project folder, or remove its chat, then reconnect." => "请恢复项目目录或移除该会话，然后重新连接。",
        "Cannot open wx2gpt" => "无法打开 wx2gpt",
        "Conversations" => "会话",
        "Settings" => "设置",
        "Copied" => "已复制",
        "Copy command" => "复制微信指令",
        "Checking Codex…" => "正在检查 Codex…",
        "Install ChatGPT" => "请安装 ChatGPT",
        "Sign in to Codex" => "请登录 Codex",
        "Check Codex" => "Codex 暂不可用",
        "Codex ready" => "Codex 已就绪",
        "Check this Mac" => "检查本机设置",
        "Check again" => "重新检查",
        "Checking Codex. Nothing is sent." => "正在检查 Codex，不会发送任何内容。",
        "Install an up-to-date ChatGPT app in Applications, then sign in to Codex." => "请将新版 ChatGPT 安装到「应用程序」，然后登录 Codex。",
        "Open ChatGPT on this Mac and sign in to Codex, then check again." => "在本机打开 ChatGPT，登录 Codex 后点击「重新检查」。",
        "Open or update ChatGPT, confirm Codex works and try again." => "请打开或更新 ChatGPT，确认 Codex 可用后重试。",
        "Test a reply in WeChat." => "发微信测试回复。",
        "Pair your own WeChat account" => "绑定你的微信",
        "Scan with your phone, then choose the default chat permission." => "用手机扫码，再选择默认聊天权限。",
        "No OpenClaw required. Credentials stay in macOS Keychain." => "无需安装 OpenClaw，微信凭据保存在系统钥匙串中。",
        "Check the network. wx2gpt keeps retrying." => "请检查网络，wx2gpt 会自动重试。",
        "Reconnect" => "重新连接",
        "Your binding expired. Forget it in Settings, then pair again." => "微信绑定已失效。请在设置中解除绑定，然后重新扫码。",
        "Check Keychain, project folders and other bot connections, then choose Reconnect." => "请检查钥匙串权限、项目目录和其他 Bot 连接，然后点击「重新连接」。",
        "Waiting for WeChat. The first connection may take up to 45 seconds." => "正在等待微信响应，首次连接可能需要 45 秒。",
        "Send menu to ClawBot for the numbered menu, or /ask safe Reply OK to test." => "向 ClawBot 发送「菜单」打开编号菜单，或发送 /ask safe Reply OK 测试只读聊天。",
        "Send menu in WeChat to choose a chat. Click a command to copy a shortcut." => "在微信发送「菜单」选择会话。点击指令可复制快捷方式。",
        "Safe chat" => "只读聊天",
        "New QR code" => "刷新二维码",
        "Pair WeChat" => "绑定微信",
        "WeChat is unreachable. Retrying; check the network." => "暂时连不上微信，正在重试，请检查网络。",
        "Edit" => "编辑",
        "Copy" => "拷贝",
        "Cut" => "剪切",
        "Paste" => "粘贴",
        "Select All" => "全选",
        "Close" => "关闭",
        "(untitled)" => "（未命名）",
        "WeChat" => "微信",
        "Not paired" => "未绑定",
        "Online" => "已连接",
        "Offline (retrying)" => "离线，正在重试",
        "WeChat binding revoked" => "微信绑定已失效",
        "Stopped after an error" => "连接异常，已停止",
        "Stopped" => "已停止",
        "Starting..." => "正在连接…",
        "Stop" => "停止连接",
        "Start" => "开始连接",
        "Pairing..." => "正在绑定…",
        "Pair WeChat..." | "Pair WeChat…" => "绑定微信…",
        "Use Existing Bot…" => "复用已有 Bot…",
        "Use your existing WeChat bot?" => "复用本机已有的微信 Bot？",
        "another wx2gpt process is already consuming this WeChat binding" => "另一份 wx2gpt 正在使用该账号，请先停止旧连接。",
        "Projects" => "项目",
        "Loading…" => "正在加载…",
        "Forget Pairing…" => "解除绑定…",
        "Open wx2gpt at login" => "登录 Mac 时打开 wx2gpt",
        "Connect automatically when wx2gpt opens" => "启动 wx2gpt 时自动连接微信",
        "Keep Mac awake on power adapter" => "接通电源时保持 Mac 唤醒",
        "Quit wx2gpt" => "退出 wx2gpt",
        "Could not load conversations" | "could not list Codex conversations" => "无法加载 Codex 会话",
        "Review the current settings before starting." | "Access changed. Review settings before starting." => "权限有变，请核对后重新连接。",
        "Codex is missing" | "Codex is unavailable" => "未找到可用的 Codex",
        "wx2gpt · Pair WeChat" => "wx2gpt · 绑定微信",
        "Contacting WeChat..." => "正在连接微信…",
        "Scan with WeChat, then confirm on the phone. Expires in 5 minutes." =>
            "用微信扫码并在手机上确认，5 分钟内有效。",
        "Could not draw the QR code." => "无法显示二维码。",
        "Scanned. Confirm on your phone..." => "扫码成功，请在手机上确认…",
        "Checking the verification code..." => "正在校验验证码…",
        "This code expired. Select New QR code and scan again." => "二维码已过期。点击「刷新二维码」后重新扫码。",
        "Verification code" => "微信验证码",
        "Verification is blocked for now. Try again later." => "验证暂不可用，请稍后再试。",
        "WeChat asked for a redirect, which wx2gpt does not follow." => "微信要求跳转到其他地址，已停止本次绑定。",
        "Discard" => "放弃",
        "WeChat paired" => "微信已绑定",
        "Done" => "完成",
        "Pairing not saved" => "未保存绑定",
        "Cancel" => "取消",
        "Could not start" | "could not start the worker" => "连接启动失败",
        "Settings unavailable. Check desktop.json and its permissions." => "无法读取设置，请检查 desktop.json 及权限。",
        "Keychain write failed" => "无法写入系统钥匙串。",
        "Keychain delete failed" => "无法删除钥匙串中的凭据。",
        "could not reach WeChat" => "无法连接微信。",
        "pairing rejected by the server" => "微信拒绝了绑定请求。",
        "unexpected pairing response" | "invalid pairing result" | "unexpected pairing status" => "微信返回的绑定信息无效。",
        "pairing result names an unexpected server" => "绑定返回了不受信任的服务器地址。",
        "OpenClaw accounts directory must be private (0700)" | "OpenClaw weixin directory must be private (0700)" | "OpenClaw account files must be private (0600) regular files" => "原有微信配置的权限不安全。请检查文件权限，或使用扫码绑定。",
        "accounts.json must hold exactly one safe account id" => "需要本机恰好一个已绑定的账号。请改用扫码绑定。",
        "account file is not valid JSON" | "account token missing" | "account owner missing" | "unexpected account baseUrl" | "invalid sync cursor" | "invalid binding" => "原有绑定无效，请重新扫码。",
        "conversation directory is missing or not canonical" => "项目目录已移动或不可用，请在 Codex 检查会话。",
        "alias or conversation already granted" => "该别名或会话已授权，请检查列表。",
        "project" => "项目",
        "WeChat replies in English" => "微信回复使用英文",
        "Project, incl. future chats" => "项目（含以后的会话）",
        "Could not confirm the Codex account and workspace." => "无法确认 Codex 账号和工作区。",
        "Could not list Codex projects." => "无法列出 Codex 项目。",
        "Could not list Codex conversations." => "无法列出 Codex 会话。",
        "alias or project already granted" => "该别名或项目已授权。",
        "project folder is missing or not canonical" => "项目目录已移动或不可用。",
        "invalid project id" => "项目 ID 无效。",
        "Codex account unavailable" => "无法确认 Codex 账号。",
        "too many project grants" => "项目授权数量已达上限。",
        "projects hidden: several, remote, moved or overlapping folders." => "个项目未列出：多个、远程、已移动或重叠的目录。",
        "Dot" => "Dot",
        "Turn On Dot…" => "开启 Dot…",
        "Turn Off Dot…" => "关闭 Dot…",
        "Local event service" => "本地事件服务",
        "Off. Use Turn On Dot above." => "未开启。请点击上方「开启 Dot」。",
        "Off." => "未开启。",
        "Running inside wx2gpt on this Mac." => "正在本机 wx2gpt 中运行。",
        "Starts with wx2gpt. Choose Start." => "随 wx2gpt 启动。请点击「启动」。",
        "Event subscription" => "事件订阅",
        "Expired. Subscribe again with a new code." => "已过期。请使用新激活码重新订阅。",
        "None yet. Subscribe to wx.requested with an activation code." => "暂无。请使用激活码订阅 wx.requested。",
        "WeChat reply" => "微信回执",
        "Agent reply" => "助手回复",
        "Verified: the callback answered a signed challenge. Refresh within 24 hours." => "已验证：回调地址正确响应了签名验证。需在 24 小时内续订。",
        "Starts with wx2gpt." => "随 wx2gpt 启动。",
        "The agent answered the test with wx_reply. Nothing went to WeChat." => "助手已用 wx_reply 回复测试，没有发到微信。",
        "The agent answered a WeChat request with a matching wx_reply." => "助手已用对应的 wx_reply 回复了微信请求。",
        "The test was refused or got no reply in time. Check the tunnel with tunnel-client doctor and the subscription." => "测试被拒绝或未及时收到回复。请用 tunnel-client doctor 检查隧道和订阅。",
        "Dot's endpoint accepted the request (2xx). Waiting for the agent's wx_reply; a 2xx alone does not show Dot works." => "Dot 端点已接收请求（2xx），正在等待助手的 wx_reply；仅有 2xx 不代表 Dot 可用。",
        "Not tested yet. Choose Test Connection once the subscription is verified." => "尚未测试。订阅验证后点击「测试连接」。",
        "None yet. Send /dot TEXT in WeChat; you can paste text after /dot." => "暂无。在微信发送 /dot 文字；可在 /dot 后粘贴文字。",
        "Test Connection" => "测试连接",
        "Sends one fixed test request through the subscription. No WeChat message is involved." => "通过订阅发送一条固定的测试请求，不涉及微信消息。",
        "WeChat accepted a Dot reply in this session. This does not show it was read." => "本次运行中微信已接受 Dot 的回复（不代表已被阅读）。",
        "Show Activation Code…" => "显示激活码…",
        "Copy Server Command" => "复制服务器命令",
        "Turn off Dot?" => "关闭 Dot？",
        "Dot activation code" => "Dot 激活码",
        "Conversation timing" => "会话时间设置",
        "Conversations per menu page" => "菜单每页会话数",
        "Reset to Defaults" => "恢复默认",
        "Search by project or folder name" => "按项目或文件夹名称搜索",
        "Hide wx2gpt" => "隐藏 wx2gpt",
        "Minimize" => "最小化",
        "Open wx2gpt" => "打开 wx2gpt",
        "Settings…" => "设置…",
        "Window" => "窗口",
        "Zoom" => "缩放",
        "Another wx2gpt may be running, or ~/.wx2gpt/desktop is not accessible." => "可能已有 wx2gpt 在运行，或 ~/.wx2gpt/desktop 无法访问。",
        "Closing this window keeps wx2gpt running. Choose Quit (⌘Q) to stop it." => "关闭窗口后 wx2gpt 仍在运行。选择“退出”（⌘Q）才会停止。",
        "Welcome" => "欢迎",
        "Experimental. Needs an eligible workspace; wx2gpt cannot check the cloud side." => "实验功能。需要符合条件的工作区；wx2gpt 无法检查云端状态。",
        "In your own OpenAI workspace tunnel, add the wx2gpt server command." => "在你自己的 OpenAI 工作区隧道中添加 wx2gpt 服务器命令。",
        "On. Only text you send with /dot or Menu → Dot reaches your Dot agent." => "已开启。只有你用 /dot 或 菜单 → Dot 发送的文字会到达你的 Dot 助手。",
        "Optional: send /dot TEXT in WeChat to reach your own Dot agent." => "可选：在微信中发送 /dot 文字，交给你自己的 Dot 助手。",
        "Pair WeChat first." => "请先配对微信。",
        "Setup, about 5 minutes" => "设置，约 5 分钟",
        "Setup: in your tunnel, add a stdio MCP server running the copied command, then subscribe to wx.requested by webhook with the activation code." => "设置：在隧道中添加运行该命令的 stdio MCP 服务器，再用激活码以 webhook 订阅 wx.requested。",
        "Subscribe to wx.requested with a one-time activation code from this page." => "使用本页提供的一次性激活码订阅 wx.requested。",
        "Turn on Dot here. Nothing connects yet." => "在这里开启 Dot。此时还不会连接任何服务。",
        "Guide" => "使用指南",
        "Next: pair WeChat on the Conversations page." => "下一步：在“会话”页面配对微信。",
        "On this Mac" => "这台 Mac",
        "Everyday" => "日常",
        "Pick a chat by number." => "回复编号选会话。",
        "Switch while a task runs." => "任务进行中也能切换。",
        "Ask another chat once." => "只问另一个会话一次。",
        "Close a menu. Tasks keep running." => "关闭菜单，任务照常进行。",
        "Back to the default chat." => "回到默认聊天。",
        "Stop default or safe chat tasks." => "可停止默认聊天和安全聊天的任务。",
        "Pause all. Resume on this Mac." => "全部暂停，在这台 Mac 上恢复。",
        "Save the current chat." => "收藏当前会话。",
        "Favorites, kept until restart." => "收藏的会话，保留到重启。",
        "Tasks reset on restart too." => "任务也在重启后清空。",
        "Dot excerpts, cleared at midnight." => "Dot 摘要，午夜清空。",
        "Switch by alias." => "按别名切换。",
        "Ask the read-only chat once." => "向只读聊天提问一次。",
        "Ways out" => "退出与停止",
        "How long things are kept" => "保留多久",
        "Advanced" => "高级",
        "Let scripts on this Mac push short notices to your WeChat." => "允许本机脚本向微信推送简短通知。",
        "Copy Example" => "复制示例",
        "Local notifications" => "本机通知",
        "Pairing" => "配对",
        "Saved on this Mac. Changing access restarts the connection." => "设置保存在这台 Mac 上。更改访问权限会重新连接。",
        "Test from Terminal" => "在终端中测试",
        "This Mac" => "这台 Mac",
        "Interface language" => "界面语言",
        "Status" => "状态",
        "A dry run checks a sample text and sends nothing." => "试运行只检查示例文字，不会发送。",
        "Cannot read settings in ~/.wx2gpt/desktop. Nothing is sent until fixed." => "无法读取 ~/.wx2gpt/desktop 中的设置，修复前不会发送。",
        "Conversation" => "会话",
        "No quiet hours" => "无免打扰时段",
        "Quiet" => "免打扰",
        "Up to" => "最多",
        "per hour" => "条/小时",
        "Name this Mac" => "给这台 Mac 起名",
        "e.g. Office Mac" => "例如 办公室 Mac",
        "Notification limits" => "通知限制",
        "Forwarding paused" => "转发已暂停",
        "Paused from WeChat" => "已在微信中暂停",
        "Messages are not forwarded until you resume here." => "在这里恢复之前，消息不会转发。",
        "Resume forwarding" => "恢复转发",
        "Name on the phone" => "手机上显示的名字",
        "Paused from WeChat with 暂停. Nothing is forwarded until you resume here." => "已在微信中发送「暂停」。在这里恢复之前，不会转发任何消息。",
        "Use up to 16 plain characters for the nickname, without paths or IDs." => "昵称最多 16 个普通字符，不要包含路径或 ID。",
        "Nickname" => "昵称",
        "Remember today's Dot messages" => "记住今天的 Dot 消息",
        "Up to 20 short excerpts in memory for 今日消息 and 追问. Cleared at midnight." => "最多在内存中保留 20 段摘要，供「今日消息」和「追问」使用。午夜清空。",
        "Settings changed elsewhere" => "设置已在别处更改",
        "Access changed, so sending stopped. Choose Start to reconnect." => "访问设置已变化，已停止发送。点「开始连接」重新连接。",
        "Add a chat" => "添加会话",
        "Share a project" => "共享项目",
        "Choose one Codex chat. In WeChat, send 切到 and its nickname or alias." => "选择一个 Codex 会话。在微信发送「切到」加昵称或别名即可切换。",
        "Includes current and future chats. WeChat can start new ones." => "包含现有和以后的会话，微信可新建会话。",
        "Search by chat, project or folder" => "按会话、项目或文件夹搜索",
        "Uses the chat’s own tools and write permissions." => "沿用原会话的工具和写入权限。",
        "Includes future chats, each with its own permissions." => "包括以后新建的会话，沿用各自权限。",
        "Nickname on the phone (optional)" => "手机上的昵称（可选）",
        "WeChat alias" => "微信别名",
        "Automatic" => "自动",
        "Automatic:" => "自动：",
        "e.g. Design" => "例如 支付",
        "Access lasts" => "授权期限",
        "WeChat replies:" => "微信回复：",
        "Approve on the phone" => "在手机上批准",
        "Follow Codex only. Review commands that need approval." => "仅适用于跟随 Codex。只提示需要审批的命令。",
        "Never expires" => "永久",
        "1 day" => "1 天",
        "7 days" => "7 天",
        "30 days" => "30 天",
        "Review…" => "核对授权…",
        "Needs review" => "待核对",
        "Codex did not list every chat in time; close and open this again to see the rest." => "Codex 没能及时列出全部会话；关闭后重新打开可查看其余会话。",
        "Check this chat again before using it:" => "使用前请再次核对此对话：",
        "Could not read this chat in Codex." => "无法在 Codex 中读取此对话。",
        "Results" => "搜索结果",
        "Chosen" => "已选择",
        "Choose one entry from the list." => "请从列表中选择一项。",
        "No matches. Try fewer words, or clear the search." => "没有匹配项。请减少关键词，或清除搜索。",
        "Choose how long access lasts." => "请选择授权期限。",
        "Choose how WeChat replies." => "请选择微信回复方式。",
        "Use a unique alias that starts with a lowercase letter, or leave it empty." => "请使用以小写字母开头、未被占用的别名，或留空自动生成。",
        "In project" => "所属项目",
        "Add chat" => "添加会话",
        "Share project" => "共享项目",
        "Chats" => "会话",
        "All" => "全部",
        "Show" => "显示",
        "Choose which chats and projects WeChat can reach." => "选择微信可以访问的会话和项目。",
        "Default chat" => "默认聊天",
        "Open in Codex" => "在 Codex 中打开",
        "Could not open the chat" => "无法打开会话",
        "Search for the chat by name in Codex." => "请在 Codex 里按名称查找这条会话。",
        "Copy phone command" => "拷贝手机指令",
        "Copy the phone word that returns to this chat. Nothing changes on this Mac." => "拷贝返回此聊天的手机指令。这台 Mac 上不会有任何变化。",
        "Copy it, then send it in WeChat to switch there. Nothing changes on this Mac:" => "拷贝后在微信中发送即可切换。这台 Mac 上不会有任何变化：",
        "Revoke access for" => "撤销访问：",
        "Name" => "名称",
        "Reply" => "回复",
        "WeChat command" => "微信指令",
        "No shared chats yet" => "还没有共享的会话",
        "Nothing of this kind is shared" => "此类别下还没有共享内容",
        "Search looks at titles, folders, projects, aliases and nicknames." => "搜索范围：标题、文件夹、项目、别名和昵称。",
        "Show all" => "显示全部",
        "Add a chat or share a project. Everything else stays private." => "添加会话或共享项目，其余保持私密。",
        "Start, then send /menu in WeChat." => "点击「开始连接」，然后在微信发送「菜单」。",
        "Open a chat with ↗. Click a command to copy it." => "点 ↗ 打开 Codex。点微信指令复制。",
        "Search" => "搜索",
        "Search chats, projects or nicknames" => "搜索会话、项目或昵称",
        "Filter the list (⌘F). Esc clears." => "筛选列表（⌘F），按 Esc 清除。",
        "Find Conversations…" => "查找会话…",
        "Startup and connection" => "启动与连接",
        "Runs in the menu bar after you sign in." => "登录 Mac 后在菜单栏运行。",
        "Connects when WeChat is paired." => "微信绑定后自动连接。",
        "Works locked or with the display off. Closing the lid may sleep." => "锁屏或关闭显示器时仍可工作。合上盖子可能会睡眠。",
        "Shown when you send 检查 (check)." => "发送「检查」时显示。",
        "Off: Simplified Chinese. This window's language is separate." => "关闭时为简体中文。此窗口的语言单独设置。",
        "Not set" => "未设置",
        "Notifications" => "通知",
        "Forget Pairing" => "解除绑定",
        "Removes this pairing and all conversation grants." => "移除此绑定以及所有会话授权。",
        "Paused from WeChat, not saved" => "微信已暂停，但没能保存",
        "Paused from WeChat. Check the settings, then resume." => "已按微信的要求暂停。请检查设置后再恢复。",
        "A pause from WeChat could not be saved. Do not start until settings can be saved." => "没能保存微信发来的暂停。请在设置能保存后再启动。",
        _ => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hits_are_never_read_as_the_total() {
        let searching = hits(1, 15, true);
        let all = hits(15, 15, false);
        if english() {
            assert_eq!(searching, "Found 1 of 15");
            assert_eq!(all, "15 available");
        } else {
            assert_eq!(searching, "找到 1 条 / 共 15 条");
            assert_eq!(all, "共 15 条");
        }
        assert_ne!(
            hits(15, 15, true),
            all,
            "a search matching all still says so"
        );
        assert_eq!(say("a", "b"), if english() { "a" } else { "b" });
    }
}
