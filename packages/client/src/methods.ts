import type {
  ConnectorEntry,
  ConnectorStart,
  IsolationSupport,
  Server,
  ServerAlternatives,
  ServerCheck,
  ServerJob,
  ServerTargets,
  Account,
  AccountLimit,
  AgentJob,
  AgentStatus,
  ModelGroup,
  ModelSource,
  BotUsage,
  BudgetState,
  KeyBalance,
  LocalServer,
  ServedModel,
  LocalTool,
  PriceInfo,
  UsageRow,
  UsageSummary,
  UsageTotal,
  Bot,
  BrowserProfiles,
  BotCreate,
  BotUpdate,
  Chat,
  CronPreview,
  CommandState,
  Shell,
  Pane,
  PaneRequest,
  RunCommand,
  Device,
  Peer,
  NetworkStatus,
  ProjectSuggestions,
  RepoChoice,
  GitCommitDetail,
  GitDiff,
  GitLog,
  GitOutcome,
  GitRefs,
  GitStash,
  GitStatus,
  FileEntry,
  FileText,
  Group,
  HostInfo,
  Item,
  ItemStatus,
  ApprovalMode,
  McpTest,
  McpVar,
  MemoryFile,
  MemoryVersion,
  TidyResult,
  AppSettings,
  SideLayout,
  MentionRef,
  Message,
  Project,
  ProjectAdd,
  ProjectAdded,
  ProjectCheck,
  ProjectPulls,
  ProjectStatus,
  ProjectUpdate,
  PendingCard,
  Uploaded,
  Routine,
  RoutineCreate,
  Run,
  Sandbox,
  SignIn,
  SimStatus,
  SimView,
  DefaultAccount,
  LibraryItem,
  LibraryDetail,
  LibraryImport,
  BotLibrary,
  BotSkill,
  McpServer,
  Trigger,
  VaultAdd,
  VaultEntry,
  Worker,
} from './generated/proto'
import type { METHODS } from './generated/methods'

/** Fields that may be `null` on the wire can be left out of params. */
/** How to run Bosun on a server; unset fields are the recommended ones. */
export interface ServerChoice {
  target: string
  port?: number
  /** "launchd", "systemd", "docker", "nohup" or "pair". */
  method?: string
  /** "tailscale", "lan" or "all". */
  network?: string
  keep_running_without_login?: boolean
}

export type Loose<T> = { [K in keyof T as null extends T[K] ? never : K]: T[K] } & {
  [K in keyof T as null extends T[K] ? K : never]?: T[K]
}

/** Which repo folder a `git.*` call is about: the project's, or one worker's worktree. */
export interface GitScope {
  project_id: string
  worker_id?: string
}

/** A time range in ms since the epoch. Left out: from the start of this month until now. */
/** Which folder a `file.*` call is about: a project's (by its id or its bot's), or a worker's worktree. */
export interface FileScope {
  project_id?: string
  bot_id?: string
  worker_id?: string
}

export interface UsageRange {
  from?: number
  to?: number
  /** Only this account's use, by name; empty = the agents' own default sign-in. Left out: all. */
  account?: string
}

export interface Attachment {
  name: string
  path: string
}

/** Every RPC method: `[params, result]`. Checked against the daemon's list below. */
export interface Methods {
  auth: [{ token: string }, { host: HostInfo }]
  pair: [{ code: string; name: string }, { host: HostInfo; token: string; device: Device }]
  'device.list': [void, Device[]]
  'device.revoke': [{ id: string }, Record<string, never>]
  'device.set_full_control': [{ id: string; on: boolean }, Record<string, never>]
  'device.leave': [void, Record<string, never>]
  'peer.list': [void, Peer[]]
  'peer.add': [{ link: string }, Peer]
  'peer.remove': [{ id: string }, Record<string, never>]
  /** Another host's main bot, through its own token here (daemon to daemon; the app does not call these). */
  'manage.remote': [{ tool: string; args?: unknown; from_owner?: boolean; from?: string }, { text?: string; ask?: { intent: string; details: string; change: unknown } }]
  'manage.remote_run': [{ change: unknown }, { text: string }]
  'host.info': [void, HostInfo]
  'host.rename': [{ name: string; tag: string }, HostInfo]
  'host.network': [void, NetworkStatus]
  'host.isolation': [void, IsolationSupport]
  /** Install the microsandbox runtime, when it is all the VM level lacks (`vm_setup`). */
  'host.vm_setup': [void, IsolationSupport]
  'host.listen': [{ ip: string | null }, NetworkStatus]
  'host.pair_link': [{ address?: string } | void, { link: string; loopback_only: boolean; expires_at: number; warning: string | null }]
  'server.targets': [void, ServerTargets]
  'server.check': [ServerChoice, ServerCheck]
  'server.install': [ServerChoice, ServerJob]
  'server.alternatives': [{ target: string }, ServerAlternatives]
  'server.job': [{ id: string }, ServerJob]
  'server.take_link': [{ id: string }, { link: string }]
  'server.cancel': [{ id: string }, Record<string, never>]
  'server.forget': [{ id: string }, Record<string, never>]
  'server.hostkey': [
    { target: string },
    { host: string; port: number; key_type: string; fingerprint: string },
  ]
  'server.trust_key': [{ target: string; fingerprint: string }, Record<string, never>]
  'server.list': [void, Server[]]
  'server.remove': [{ id: string; delete_data?: boolean }, Record<string, never>]
  'project.list': [void, Project[]]
  'project.get': [{ id: string }, Project]
  'project.check': [{ path: string }, ProjectCheck]
  'suggest.repos': [void, RepoChoice[]]
  'suggest.project': [{ id: string }, ProjectSuggestions]
  'suggest.tools': [{ bot_id: string }, { tool: string; note: string }[]]
  'suggest.config_dirs': [{ harness: string }, string[]]
  'suggest.github': [void, string[]]
  'project.add': [Loose<Omit<ProjectAdd, 'init_git' | 'routines'>> & { init_git?: boolean; routines?: boolean }, ProjectAdded]
  'project.update': [Loose<ProjectUpdate>, Project]
  'project.remove': [{ id: string }, null]
  'project.status': [{ id: string }, ProjectStatus]
  'project.pulls': [{ id: string; refresh?: boolean }, ProjectPulls]
  'project.worktrees.prune': [{ id: string }, number]
  'command.list': [{ project_id: string }, CommandState[]]
  'command.start': [{ project_id: string; name: string }, CommandState]
  'command.stop': [{ project_id: string; name: string }, CommandState]
  'command.log': [{ project_id: string; name: string; lines?: number }, string]
  'command.suggest': [{ project_id: string }, RunCommand[]]
  'shell.list': [{ bot_id: string }, Shell[]]
  'shell.start': [{ bot_id: string; cols?: number; rows?: number }, Shell]
  'shell.close': [{ id: string }, Record<string, never>]
  'shell.read': [{ id: string; lines?: number }, string]
  'pane.get': [{ bot_id: string }, Pane]
  'pane.open': [{ bot_id: string; url: string }, Pane]
  'pane.close': [{ bot_id: string }, Pane]
  'pane.report': [{ bot_id: string; url: string; title?: string }, null]
  'pane.take': [void, PaneRequest[]]
  'pane.done': [{ id: string; ok: boolean; value?: unknown }, null]
  'git.log': [GitScope & { skip?: number; limit?: number; all?: boolean; search?: string }, GitLog]
  'git.refs': [GitScope, GitRefs]
  'git.status': [GitScope, GitStatus]
  'git.diff': [GitScope & { kind: 'worktree' | 'index' | 'commit' | 'range' | 'base'; path?: string; commit?: string; from?: string; to?: string; context?: number }, GitDiff]
  'git.commit.show': [GitScope & { id: string }, GitCommitDetail]
  'git.stashes': [GitScope, GitStash[]]
  'git.stage': [GitScope & { paths: string[] }, null]
  'git.unstage': [GitScope & { paths: string[] }, null]
  'git.discard': [GitScope & { paths: string[] }, null]
  'git.commit': [GitScope & { message: string }, string]
  'git.branch.create': [GitScope & { name: string }, null]
  'git.branch.switch': [GitScope & { name: string }, null]
  'git.stash.push': [GitScope & { message?: string }, null]
  'git.stash.pop': [GitScope & { index?: number }, null]
  'git.push': [GitScope, string]
  'git.fetch': [GitScope, null]
  'git.pull': [GitScope & { mode?: 'merge' | 'rebase' }, GitOutcome]
  'git.merge': [GitScope & { name: string }, GitOutcome]
  'git.rebase': [GitScope & { name: string }, GitOutcome]
  'git.resolve': [GitScope & { paths: string[]; side?: 'ours' | 'theirs' }, null]
  'git.op.continue': [GitScope, GitOutcome]
  'git.op.abort': [GitScope, null]
  'file.tree': [FileScope & { path?: string }, FileEntry[]]
  'file.read': [FileScope & { path: string }, FileText]
  'file.write': [FileScope & { path: string; text: string; base_hash?: string }, FileText]
  'file.find': [FileScope & { query: string; limit?: number }, string[]]
  'account.list': [void, Account[]]
  'account.add': [
    {
      name: string
      harness: string
      config_dir?: string
      fallback_order?: number
      /** "login" (default) or "api". */
      kind?: string
      provider?: string
      base_url?: string
      /** Name or id of the vault entry that holds the key. */
      vault_key?: string
      model?: string
    },
    Account,
  ]
  'account.remove': [{ id: string }, null]
  'account.defaults': [void, DefaultAccount[]]
  'account.signin.start': [{ harness: string; provider?: 'openrouter'; model?: string; paste?: boolean }, SignIn]
  'account.signin.code': [{ id: string; code: string }, SignIn]
  'account.signin.get': [{ id: string }, SignIn]
  'account.signin.cancel': [{ id: string }, SignIn]
  'localtool.list': [void, LocalTool[]]
  'localmodel.servers': [void, LocalServer[]]
  'localmodel.start': [{ kind: string }, null]
  'localtool.install': [{ id: string; model?: string }, null]
  'sim.status': [void, SimStatus]
  'sim.setup': [{ platform: 'ios' | 'android' }, null]
  'sim.cancel': [{ platform: 'ios' | 'android' }, null]
  'sim.boot': [{ id: string }, null]
  'sim.shutdown': [{ id: string }, null]
  'sim.view': [{ id: string }, SimView]
  'sim.screenshot': [{ id: string }, string]
  'sim.tap': [{ id: string; x: number; y: number }, null]
  'sim.swipe': [{ id: string; x: number; y: number; x2: number; y2: number }, null]
  'sim.type': [{ id: string; text: string }, null]
  'sim.button': [{ id: string; name: string }, null]
  'sim.used': [{ bot_id: string }, string | null]
  'sim.use': [{ bot_id: string; id: string }, null]
  'localtool.select': [{ id: string; model: string }, null]
  'localtool.model.remove': [{ id: string; model: string }, null]
  'localtool.cancel': [{ id: string }, null]
  'localtool.give': [{ id: string; bot_id: string; on: boolean }, null]
  'localtool.remove': [{ id: string }, null]
  'account.balance': [{ id: string }, KeyBalance]
  'usage.summary': [UsageRange, UsageSummary]
  'usage.list': [UsageRange & { limit?: number }, UsageRow[]]
  'usage.by': [{ key: 'message' | 'worker' | 'run'; chat_id?: string }, UsageTotal[]]
  'usage.bot': [{ id: string }, BotUsage]
  'usage.limits': [void, AccountLimit[]]
  'budget.get': [{ scope: 'bot' | 'project'; scope_id: string }, BudgetState]
  'budget.set': [{ scope: 'bot' | 'project'; scope_id: string; daily_usd?: number | null; monthly_usd?: number | null }, BudgetState]
  'prices.info': [void, PriceInfo]
  'prices.refresh': [void, PriceInfo]
  'model.list': [void, string[]]
  /** What an agent runs, grouped by where it runs (its sign-in first). `null`: not installed. */
  'model.choices': [{ harness: string }, ModelGroup[] | null]
  'agent.list': [void, AgentStatus[]]
  'agent.signin.add': [{ harness: string }, SignIn]
  /** Sign a sign-in in again in its own folder; `id` empty: the agent's own. */
  'agent.signin.again': [{ harness: string; id?: string }, SignIn]
  /** `id` empty: the agent's own sign-in ("System default"). */
  'agent.signin.use': [{ harness: string; id: string }, null]
  'agent.signin.remove': [{ id: string }, null]
  'agent.install': [{ harness: string }, AgentJob]
  'agent.update': [{ harness: string }, AgentJob]
  'source.list': [void, ModelSource[]]
  'source.add_key': [{ provider: 'anthropic' | 'openai' | 'compatible'; vault_key: string; base_url?: string; name?: string }, Account]
  'source.remove': [{ id: string }, null]
  'source.openrouter.signin': [{ paste?: boolean }, SignIn]
  'bot.list': [void, Bot[]]
  'bot.get': [{ id: string }, Bot]
  'bot.create': [Loose<BotCreate>, Bot]
  'bot.update': [Loose<BotUpdate>, Bot]
  'bot.set_avatar': [{ bot_id: string; data_url?: string | null }, Bot]
  'bot.avatar': [{ bot_id: string }, { data_url: string | null }]
  'bot.delete': [{ id: string }, null]
  'computer.list': [void, Sandbox[]]
  'computer.start': [{ bot_id: string }, null]
  'computer.stop': [{ bot_id: string }, null]
  'computer.destroy': [{ bot_id: string }, null]
  'computer.set_mode': [{ bot_id: string; mode: 'private' | 'team' }, null]
  'computer.screen': [{ bot_id: string; control?: boolean }, { path: string; width: number; height: number; control: boolean }]
  'computer.release': [{ bot_id: string }, null]
  'shot.get': [{ id: string }, string]
  'vault.list': [void, VaultEntry[]]
  'vault.add': [Loose<VaultAdd>, VaultEntry]
  'vault.delete': [{ id: string }, null]
  'vault.set_totp': [{ id: string; totp_seed: string | null }, VaultEntry]
  'cookies.browsers': [void, BrowserProfiles[]]
  'cookies.import': [{ browser: string; profile: string; domains: string[] }, VaultEntry[]]
  'group.list': [void, Group[]]
  'group.create': [{ name: string; bot_ids: string[] }, Group]
  'group.update': [{ chat_id: string; name?: string; bot_ids?: string[] }, Group]
  'group.delete': [{ chat_id: string }, null]
  'group.memory.get': [{ chat_id: string }, string]
  'group.memory.set': [{ chat_id: string; text: string }, null]
  'chat.list': [void, Chat[]]
  'chat.get': [{ chat_id: string }, Chat]
  'chat.messages': [{ chat_id: string; before_seq?: number; limit?: number }, Message[]]
  'chat.send': [{ chat_id: string; text: string; attachments?: Attachment[]; mentions?: MentionRef[]; skill?: string }, Message]
  'chat.subscribe': [{ chat_id: string }, null]
  'chat.unsubscribe': [{ chat_id: string }, null]
  'chat.cancel': [{ chat_id: string }, boolean]
  /** The owner's messages that wait for the turn before them, per chat, in the order they run. */
  'chat.queued': [void, Record<string, string[]>]
  /** Send a waiting message now: the running turn stops (its waiting card closes) and this runs next. */
  'chat.steer': [{ chat_id: string; message_id: string }, null]
  /** Take a waiting message back before it runs; its text comes back to edit. */
  'chat.unqueue': [{ chat_id: string; message_id: string }, { text: string }]
  'chat.resend': [{ message_id: string }, null]
  'chat.clear': [{ chat_id: string }, Message]
  'chat.archive': [{ chat_id: string; before_seq?: number; limit?: number }, Message[]]
  'chat.compact': [{ chat_id: string }, number]
  'chat.seed': [{ chat_id: string; count: number; rich?: boolean }, number]
  'chat.read': [{ chat_id: string; seq?: number }, null]
  'chat.unread': [{ chat_id: string }, null]
  'card.answer': [{ card_id: string; answer: string }, null]
  'card.pending': [void, PendingCard[]]
  /** `data` is the file as base64, 8 MB at most. The result attaches to `chat.send`. */
  'file.upload': [{ name: string; data: string }, Uploaded]
  'harness.list': [void, string[]]
  'harness.models': [{ harness: string }, ServedModel[] | null]
  'approval.rules': [{ bot_id: string }, { tool: string; rule: string }[]]
  'approval.rule.set': [{ bot_id: string; tool: string; rule: string }, null]
  'item.list': [{ bot_id?: string }, Item[]]
  'item.add': [{ bot_id: string; title: string; body?: string; status?: ItemStatus }, Item]
  'item.set': [{ id: string; status?: ItemStatus; title?: string; body?: string }, Item]
  'item.comment': [{ id: string; text: string }, Item]
  'item.delete': [{ id: string }, null]
  'memory.read': [{ bot_id: string; name?: string }, string]
  'memory.write': [{ bot_id: string; name?: string; text: string }, null]
  'memory.files': [{ bot_id: string }, MemoryFile[]]
  'memory.delete': [{ bot_id: string; name: string }, null]
  'memory.history': [{ bot_id?: string; chat_id?: string }, MemoryVersion[]]
  'memory.add': [{ bot_id?: string; chat_id?: string; fact: string }, string]
  'memory.restore': [{ bot_id?: string; chat_id?: string; id: number }, null]
  'memory.tidy': [{ bot_id: string }, TidyResult]
  'settings.get': [void, AppSettings]
  'settings.set': [Partial<AppSettings>, AppSettings]
  'side.get': [void, SideLayout]
  'side.set': [SideLayout, SideLayout]
  /** The list of every machine as one, kept on the owner's own computer (rows `bot:<host id>/<id>`). */
  'side.get_all': [void, SideLayout]
  'side.set_all': [SideLayout, SideLayout]
  'library.list': [{ kind?: 'skill' | 'mcp' | 'tool' } | undefined, LibraryItem[]]
  'library.get': [{ id: string }, LibraryDetail]
  'library.skill.write': [{ id?: string; name?: string; text: string; files?: { path: string; text: string }[] }, LibraryItem]
  'library.skill.import': [{ source: string }, LibraryImport]
  'library.mcp.add': [{ server: McpServer; bot_ids?: string[] }, LibraryItem]
  'library.mcp.update': [{ id: string; server: McpServer }, LibraryItem]
  'library.delete': [{ id: string }, Record<string, never>]
  'connector.catalog': [Record<string, never>, ConnectorEntry[]]
  'connector.search': [{ query: string }, ConnectorEntry[]]
  'connector.connect': [
    { url?: string; name?: string; item_id?: string; bot_ids?: string[]; client_id?: string; client_secret?: string },
    ConnectorStart,
  ]
  'connector.finish': [{ address: string }, LibraryItem]
  'library.assign': [{ id: string; mode: 'all' | 'some' | 'none'; bot_ids?: string[] }, LibraryItem]
  'library.toggle': [{ id: string; bot_id: string; on: boolean }, LibraryItem]
  'library.undo': [{ message_id: string }, Message]
  'library.take_mcp': [{ bot_id: string }, BotLibrary]
  'bot.library': [{ bot_id: string }, BotLibrary]
  'bot.skills': [{ bot_id: string }, BotSkill[]]
  'mcp.test': [{ id?: string; name?: string; command?: string; url?: string; headers?: McpVar[]; env?: McpVar[] }, McpTest]
  'routine.preview': [{ expr: string; timezone?: string }, CronPreview]
  'routine.list': [{ bot_id?: string }, Routine[]]
  'routine.create': [Loose<RoutineCreate>, Routine]
  'routine.update': [
    { id: string; name?: string; prompt?: string; triggers?: Trigger[]; filters?: string[]; timezone?: string; active?: boolean; in_chat?: boolean; remember_items?: boolean; approval_mode?: ApprovalMode | null },
    Routine,
  ]
  'routine.delete': [{ id: string }, null]
  'routine.run': [{ id: string; test?: boolean }, Run]
  'run.list': [{ routine_id?: string; limit?: number }, Run[]]
  'worker.list': [{ bot_id?: string }, Worker[]]
  'worker.read': [{ id: string; lines?: number }, string]
  'worker.send': [{ id: string; text: string }, null]
  'worker.stop': [{ id: string }, null]
  'worker.remove': [{ id: string }, null]
  'worker.pr.refresh': [{ id: string }, boolean]
}

export type Method = keyof Methods
export type Params<M extends Method> = Methods[M][0]
export type Result<M extends Method> = Methods[M][1]

// The daemon's list and this map must name the same methods.
type Daemon = (typeof METHODS)[number]
type Missing = Exclude<Daemon, Method>
type Extra = Exclude<Method, Daemon>
export const methodsInStep: [Missing, Extra] extends [never, never] ? true : { missing: Missing; extra: Extra } = true
