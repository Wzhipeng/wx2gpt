//! The interface preference is local to this Mac and independent of WeChat access.
use objc2::rc::Retained;
use objc2_foundation::{NSString, NSUserDefaults};

const ENGLISH: &str = "UseEnglishInterface";

fn english() -> bool {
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
        "Waiting for Keychain" => "等待读取钥匙串",
        "Check for a macOS prompt for wx2gpt. Enter your password only in the system dialog." => "请检查 macOS 是否弹出 wx2gpt 的钥匙串授权请求。密码只在系统弹窗中输入。",
        "Keychain unavailable" => "无法读取钥匙串",
        "Connection locked" => "连接被锁定",
        "Folder unavailable" => "项目目录不可用",
        "Unlock your login keychain and retry. If the token was removed, pair again in Settings." => "请解锁登录钥匙串并重试。如已删除微信凭据，请在设置中解除绑定后重新扫码。",
        "Quit any other gateway using this bot and check the desktop folder permissions." => "请退出占用此 Bot 的其他程序，并检查 ~/.wx2gpt/desktop 目录权限。",
        "Restore the original project folder, or revoke its conversation here before restarting." => "请恢复原项目目录或在下方撤销对应会话的授权，然后重新连接。",
        "Cannot open wx2gpt" => "无法打开 wx2gpt",
        "Check the WX menu for another instance and check access to ~/.wx2gpt/desktop." => "请检查菜单栏 WX 是否已在运行，并确认当前用户可访问 ~/.wx2gpt/desktop。",
        "Conversations" => "会话",
        "Settings" => "设置",
        "Quick guide" => "使用指南",
        "Copied" => "已复制",
        "Copy command" => "复制微信指令",
        "Checking Codex…" => "正在检查 Codex…",
        "Install ChatGPT" => "请安装 ChatGPT",
        "Sign in to Codex" => "请登录 Codex",
        "Check Codex" => "Codex 暂不可用",
        "Codex ready" => "Codex 已就绪",
        "Check this Mac" => "检查本机设置",
        "Check again" => "重新检查",
        "Checking the local Codex account. No messages will be sent." => "正在检查本机的 Codex 登录状态，不会发送消息。",
        "Install an up-to-date ChatGPT app in Applications, then sign in to Codex." => "请将新版 ChatGPT 安装到「应用程序」，然后登录 Codex。",
        "Open ChatGPT on this Mac and sign in to Codex, then check again." => "在本机打开 ChatGPT，登录 Codex 后点击「重新检查」。",
        "Open or update ChatGPT, confirm Codex works and try again." => "请打开或更新 ChatGPT，确认 Codex 可用后重试。",
        "The local account is available. Test a reply in WeChat to check the model." => "已找到本机账号。连接后，发一条微信验证模型能否回复。",
        "Connect WeChat to Codex" => "连接微信与 Codex",
        "Pair your own WeChat account" => "绑定你的微信",
        "Scan with your phone. New conversations start with read-only access." => "用手机微信扫码，确认后即可开始只读聊天。",
        "No OpenClaw required. Credentials stay in macOS Keychain." => "无需安装 OpenClaw，微信凭据保存在系统钥匙串中。",
        "Close the window to keep running. Reopen from WX in the menu bar." => "关窗后继续在后台运行。点击菜单栏 WX 可重新打开。",
        "Check the network. wx2gpt will reconnect automatically." => "请检查网络，wx2gpt 会自动重连。",
        "Your binding expired. Forget it in Settings, then pair again." => "微信绑定已失效。请在设置中解除绑定，然后重新扫码。",
        "Check Keychain, project folders and other bot connections. Then start again." => "请检查钥匙串权限、项目目录和其他 Bot 连接，然后重试。",
        "Waiting for WeChat. The first connection may take up to 45 seconds." => "正在等待微信响应，首次连接可能需要 45 秒。",
        "Choose Start, then send /projects in WeChat." => "点击「开始连接」，然后在微信中发送 /projects。",
        "Send /ask safe Reply OK to ClawBot. Add an existing conversation when ready." => "发送 /ask safe Reply OK 验证只读聊天。也可添加已有的项目会话。",
        "Click a command to copy it. Send it in WeChat to switch for 15 minutes." => "点击复制指令，发给微信里的 Bot 即可切换会话，选择保留 15 分钟。",
        "Safe chat" => "只读聊天",
        "No shared conversations yet" => "还没有授权项目会话",
        "Use Add Conversation to share one Codex chat. All other conversations stay private." => "点击「添加会话」选择一条 Codex 会话。未授权的会话不会开放给微信。",
        "Launch the app when you sign in to your Mac." => "登录后自动在菜单栏运行。",
        "Pair first. Enable both switches to connect after login." => "绑定后可开启。前两项同时开启，登录后就会自动连接。",
        "Allows display sleep and locking. Leave the lid open." => "可以锁屏和熄屏。使用笔记本时请勿合盖。",
        "Forgetting removes this pairing and all conversation grants." => "解除绑定将一并删除本机的会话授权。",
        "List available chats and the current selection." => "查看可用会话和当前选择。",
        "Test a read-only answer from Codex." => "验证 Codex 能否在只读模式下回复。",
        "Check for a pending request." => "查看是否正在等待回复。",
        "Return to read-only chat." => "退出项目，回到默认只读聊天。",
        "New QR code" => "刷新二维码",
        "WeChat is unreachable. Retrying with the same code. Check your network or request a new code." => "暂时无法连接微信，正在重试。请检查网络或刷新二维码。",
        "Edit" => "编辑",
        "Copy" => "拷贝",
        "Cut" => "剪切",
        "Paste" => "粘贴",
        "Select All" => "全选",
        "Close" => "关闭",
        "Open wx2gpt…" => "打开 wx2gpt…",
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
        "Connect your own WeChat account" => "用自己的微信扫码绑定",
        "Scan the pairing code with your phone and confirm on this Mac." => "点击「绑定微信」，用手机微信扫码，再回到 Mac 确认。",
        "Your first chat is read-only. Choose which conversations to share." => "默认是只读聊天。只有你在这台 Mac 上授权的会话才能通过微信访问。",
        "Use Existing Bot…" => "复用已有 Bot…",
        "Use your existing WeChat bot?" => "复用本机已有的微信 Bot？",
        "Stop the old gateway first. This copies the single local OpenClaw bot token into macOS Keychain. The original files stay on this Mac. No project permissions are copied. Only continue if this is your own account." =>
            "请先停止旧网关。wx2gpt 会把本机唯一的 OpenClaw 微信凭据保存到系统钥匙串，保留原文件，不导入项目权限。请确认这是你自己的账号。",
        "Could not use this bot" => "无法复用此 Bot",
        "another wx2gpt process is already consuming this WeChat binding" => "另一份 wx2gpt 正在使用该账号，请先停止旧连接。",
        "Projects" | "Codex conversations" => "Codex 项目会话",
        "In WeChat, send /projects to list aliases or /leave to return to safe chat." =>
            "在微信发送 /projects 查看授权列表，发送 /leave 返回只读聊天。",
        "Grant a Conversation..." | "Add Conversation…" => "添加会话…",
        "Add Conversation" => "添加会话",
        "Loading…" | "Loading conversations..." => "正在加载…",
        "safe (managed, read-only, no tools)" => "safe（只读，不使用工具）",
        "Default  ·  Read-only, no tools" => "默认聊天  ·  只读，不使用工具",
        "Filtered replies" | "Filtered text replies" | "text replies" => "过滤后返回文字",
        "Status only" | "status only" => "仅返回状态",
        "Revoke…" => "撤销…",
        "Revoke" => "撤销",
        "Forget Pairing..." | "Forget Pairing…" => "解除绑定…",
        "Background" => "后台运行",
        "Open at Login" | "Open wx2gpt at login" => "登录 Mac 时打开 wx2gpt",
        "Start Automatically at Launch" | "Connect automatically when wx2gpt opens" => "启动 wx2gpt 时自动连接微信",
        "Keep Mac awake on power adapter" => "接通电源时保持 Mac 唤醒",
        "Keep Mac Awake on Power Adapter" => "接通电源时保持 Mac 唤醒（允许锁屏和熄屏）",
        "Close this window to keep wx2gpt in the WX menu." => "关闭窗口后继续在后台运行，点击菜单栏 WX 可重新打开。",
        "Quit wx2gpt" => "退出 wx2gpt",
        "Add a Codex conversation" => "添加 Codex 项目会话",
        "Choose one conversation. An alias starts with a lowercase letter and uses up to 16 lowercase letters, numbers, hyphens or underscores. By default WeChat receives status only." =>
            "每次授权一条会话。别名以小写字母开头，可用小写字母、数字、短横线和下划线，最多 16 位。默认仅返回状态。",
        "Search by project, conversation or folder" => "搜索项目名、会话标题或目录",
        "WeChat alias, e.g. web (optional)" => "微信别名，如 web（留空自动生成）",
        "Send filtered text replies to WeChat" => "将过滤后的文字回复发到微信",
        "No matching conversations" => "未找到匹配的会话",
        "Review" => "核对授权",
        "Grant this conversation?" => "允许微信访问这条会话？",
        "Messages from your WeChat account will run with this conversation’s full Codex permissions, including any tools and file writes. Status-only mode still runs the task." =>
            "微信发来的任务将沿用这条 Codex 会话的所有权限，包括已允许的工具和文件写入。选择「仅返回状态」仍会执行任务。",
        "Continuing reconnects WeChat, clears /use and may interrupt pending replies." =>
            "继续后将重新连接微信，清除 /use 选择，可能中断尚未返回的回复。",
        "Revoke access?" => "撤销微信访问权限？",
        "WeChat will lose access. Tasks already submitted to Codex can still run." =>
            "微信将无法访问这条会话。已经提交给 Codex 的任务仍可能继续运行。",
        "Choose another alias" => "请换一个别名",
        "Use a unique alias starting with a lowercase letter. Leave it empty for an automatic suggestion." =>
            "请使用以小写字母开头且未被占用的别名。留空可自动生成。",
        "Conversation limit reached" => "会话数量已达上限",
        "Revoke one of the 16 conversations to add another." => "最多授权 16 条会话，请先撤销一条。",
        "Could not load conversations" | "could not list Codex conversations" => "无法加载 Codex 会话",
        "No conversations to add" => "没有可添加的会话",
        "Open a local, non-archived conversation in Codex. Already granted conversations are hidden." =>
            "请在 Codex 中打开一条未归档的本地会话。已授权的会话不会重复显示。",
        "Access changed" => "权限已变更",
        "Review the current settings and try again." => "请检查当前设置后重试。",
        "Review the current settings before starting." | "Access changed. Review settings before starting." => "权限有变，请核对后重新连接。",
        "Could not update access" => "无法更新授权",
        "Codex is missing" | "Codex is unavailable" => "未找到可用的 Codex",
        "Install ChatGPT in Applications and sign in to Codex before connecting." |
        "Install the ChatGPT desktop app in Applications and sign in to Codex. Then choose Pair WeChat from the WX menu." =>
            "请在「应用程序」中安装兼容的 ChatGPT 桌面版并登录 Codex，再绑定微信。",
        "wx2gpt · Pair WeChat" => "wx2gpt · 绑定微信",
        "Contacting WeChat..." => "正在连接微信…",
        "Scan this code with WeChat on your phone, then confirm there. The code expires in 5 minutes." =>
            "用手机微信扫码并确认，二维码 5 分钟内有效。",
        "Could not draw the QR code." => "无法显示二维码。",
        "Scanned. Confirm on your phone..." => "扫码成功，请在手机上确认…",
        "Checking the verification code..." => "正在校验验证码…",
        "This code expired. Select New QR code and scan again." => "二维码已过期。点击「刷新二维码」后重新扫码。",
        "Verification code" => "微信验证码",
        "Enter the verification code shown in WeChat on your phone." => "请输入手机微信显示的验证码。",
        "Invalid code" => "验证码无效",
        "Use the 4-16 letters or digits shown in WeChat." => "请输入微信显示的 4 至 16 位字母或数字。",
        "Verification is blocked for now. Try again later." => "验证暂不可用，请稍后再试。",
        "WeChat asked for a redirect, which wx2gpt does not follow." => "微信要求跳转到其他地址，已停止本次绑定。",
        "Pair this WeChat account with wx2gpt?" => "将此微信账号绑定到 wx2gpt？",
        super::pairing_window::PAIR_WARNING =>
            "请只绑定你自己的微信账号。此账号可以向本机 Codex 发送消息。\n\n默认仅能访问不使用工具的只读聊天 safe。已有项目会话需要在 Mac 上逐条授权，可随时解除绑定。",
        "Pair" => "绑定",
        "Discard" => "放弃",
        "WeChat paired" => "微信已绑定",
        "Once online, send a message to ClawBot for read-only chat. You can add a conversation now or later in the wx2gpt window." =>
            "连接后可直接在微信向 ClawBot 发送消息进行只读聊天。现在或稍后都可以在窗口中添加项目会话。",
        "Done" => "完成",
        "Pairing not saved" => "未保存绑定",
        "Forget the WeChat pairing?" => "解除微信绑定？",
        "This stops wx2gpt, deletes the bot token from the Keychain, and removes all project grants and message state. You will need to scan again to use wx2gpt." =>
            "将停止连接，删除钥匙串中的 Bot 凭据，以及全部项目授权和消息状态。下次使用需要重新绑定。",
        "Continue" => "继续",
        "Cancel" => "取消",
        "Could not start" | "could not start the worker" => "连接启动失败",
        "Could not keep Mac awake" => "无法保持 Mac 唤醒",
        "The system power helper could not start." => "无法启动系统电源管理工具。",
        "Could not change the login item" => "无法更新登录项",
        "macOS refused the change. Check System Settings > General > Login Items." =>
            "请在「系统设置 → 通用 → 登录项」中检查 wx2gpt 是否获准启动。",
        "Settings unavailable. Check desktop.json and its permissions." => "无法读取设置，请检查 desktop.json 及权限。",
        "Keychain write failed" => "无法写入系统钥匙串。",
        "Keychain delete failed" => "无法删除钥匙串中的凭据。",
        "could not reach WeChat" => "无法连接微信。",
        "pairing rejected by the server" => "微信拒绝了绑定请求。",
        "unexpected pairing response" | "invalid pairing result" | "unexpected pairing status" => "微信返回的绑定信息无效。",
        "pairing result names an unexpected server" => "绑定返回了不受信任的服务器地址。",
        "OpenClaw accounts directory must be private (0700)" | "OpenClaw weixin directory must be private (0700)" |
        "OpenClaw account files must be private (0600) regular files" => "原有微信配置的权限不安全。请检查文件权限，或使用扫码绑定。",
        "accounts.json must hold exactly one safe account id" => "需要本机恰好一个已绑定的账号。请改用扫码绑定。",
        "account file is not valid JSON" | "account token missing" | "account owner missing" |
        "unexpected account baseUrl" | "invalid sync cursor" | "invalid binding" => "原有绑定无效，请重新扫码。",
        "conversation directory is missing or not canonical" => "项目目录已移动或不可用，请在 Codex 检查会话。",
        "alias or conversation already granted" => "该别名或会话已授权，请检查列表。",
        _ => text,
    }
}
