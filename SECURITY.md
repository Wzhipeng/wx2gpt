# Security

## Report a concern

Use **Security → Report a vulnerability** in this repository to contact the maintainer privately. Include the affected version, platform, expected behavior and a minimal example with fabricated data. Keep reports about credentials and access control out of public issues.

Never include WeChat QR codes, pairing or receive codes, session tokens, chat transcripts, signing keys, or real project data. If a credential may have been exposed, revoke it with its issuer. Stop wx2gpt and revoke a compromised binding in WeChat before pairing again.

## Before connecting a project

- Pair only a WeChat account that you control. Anyone who controls that account can send requests to the conversations you grant.
- Choose the default chat permission deliberately. **This Mac** lets whoever controls the paired WeChat account run commands and change any file your macOS user can; **Read only** uses no tools. Only the Mac can change the level. Review a conversation's Codex permissions before granting it. **WeChat replies** is **Status + answer** for new grants; **Status only** hides reply text but still allows tasks to run.
- **Answer + files** and **Approve on the phone** are off until you turn them on for a chat, project or the default chat. Only text is checked for likely secrets; images and PDFs a task saves can expose private data. Approvals run one command once, and anyone who controls the paired WeChat account can give them.
- Treat the local macOS user and any local MCP client you run as trusted. Do not expose the local socket to a network.
- Keep secrets out of messages and files. Filtering is best effort and does not inspect the contents of binary attachments. WeChat and the Codex service receive the data needed to fulfill a request.
- Daily tasks run unattended with the permissions of their shared chats. Review saved instructions before enabling them. Confirm a voice transcript only after checking both the words and the destination.
- For Dot, create only a restricted key with Tunnels Read and Use, in your own workspace. Never enter an admin key. Revoke the key on the OpenAI Platform if it may have been exposed.
- Build from a trusted checkout or use a verified release. Do not disable Gatekeeper or paste credentials into build scripts.

See [Security and delivery](docs/security.md) for storage, network destinations and failure handling.
