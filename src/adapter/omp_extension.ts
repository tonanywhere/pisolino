import { statSync } from "node:fs";
import type {
	AgentEndEvent,
	AsyncJobSnapshot,
	ExtensionAPI,
	ExtensionContext,
	SessionShutdownEvent,
} from "@oh-my-pi/pi-coding-agent";
import { AgentRegistry, type AgentRef } from "@oh-my-pi/pi-coding-agent/registry/agent-registry";
import { LifecycleWriter } from "./omp_socket_writer";
import { ShutdownGate, ControlBuffer, type Control, type Snapshot } from "./omp_shutdown_gate";

const SOCKET_ENV = "PISOLINO_OMP_SOCKET";
const AUTH_ENV = "PISOLINO_OMP_AUTH";
const ROOT_AGENT_ENV = "PISOLINO_OMP_ROOT_AGENT_ID";
const ACCEPTED_DELIVERY_TIMEOUT_MS = 1000;
const MAX_RECORD_BYTES = 64 * 1024;

type LiveSession = NonNullable<AgentRef["session"]>;

function isDescendant(refs: readonly AgentRef[], rootId: string, id: string): boolean {
	const parents = new Map(refs.map(ref => [ref.id, ref.parentId]));
	const seen = new Set<string>();
	for (let current: string | undefined = id; current && !seen.has(current); current = parents.get(current)) {
		if (current === rootId) return true;
		seen.add(current);
	}
	return false;
}

function hasConversationalHistory(sessionFile: string | undefined, sessionManager: ExtensionContext["sessionManager"]): boolean {
	if (!sessionFile) return false;
	try {
		if (!statSync(sessionFile).isFile()) return false;
	} catch {
		return false;
	}
	return sessionManager
		.getBranch()
		.some(entry => entry.type === "message" && (entry.message.role === "user" || entry.message.role === "assistant"));
}

function pendingDeliveryCount(snapshot: AsyncJobSnapshot | null): number | undefined {
	if (!snapshot) return undefined;
	return snapshot.delivery.queued + (snapshot.delivery.delivering ? 1 : 0);
}

export default function ompExtension(pi: ExtensionAPI): void {
	const configuredSocketPath = Bun.env[SOCKET_ENV];
	const configuredAuth = Bun.env[AUTH_ENV];
	const rootAgentId = Bun.env[ROOT_AGENT_ENV] || undefined;
	if (!configuredSocketPath || !configuredAuth) return;
	const socketPath: string = configuredSocketPath;
	const auth: string = configuredAuth;

	let closed = false;
	let nextSeq = 0;
	let socket: Bun.Socket<undefined> | undefined;
	let connecting: Promise<void> | undefined;
	const controlBuffer = new ControlBuffer();
	let latestSnapshot: Snapshot | undefined;
	let currentContext: ExtensionContext | undefined;
	let registryUnsubscribe: (() => void) | undefined;
	let timerStarted = false;
	let historyKey: string | undefined;
	let savedHistory = false;
	let shutdownGate: ShutdownGate | undefined;
	let writer: LifecycleWriter | undefined;

	function isRoot(ctx: ExtensionContext): boolean {
		return ctx.agent.kind === "main" && (rootAgentId === undefined || ctx.agent.id === rootAgentId);
	}

	function close(): void {
		closed = true;
		controlBuffer.reset();
		shutdownGate?.connectionLost();
		writer?.close();
		registryUnsubscribe?.();
		registryUnsubscribe = undefined;
		const current = socket;
		socket = undefined;
		current?.end();
	}

	async function connect(): Promise<void> {
		if (closed || socket) return;
		if (connecting) return connecting;
		const { promise, resolve, reject } = Promise.withResolvers<void>();
		let opened = false;
		let connection: Bun.Socket<undefined> | undefined;
		connecting = promise.finally(() => {
			connecting = undefined;
		});
		Bun.connect({
			unix: socketPath,
			socket: {
				open(connected) {
					if (closed) {
						connected.end();
						resolve();
						return;
					}
					opened = true;
					connection = connected;
					controlBuffer.reset();
					socket = connected;
					resolve();
				},
				data(connected, data) {
					if (socket === connected) receive(data);
				},
				close() {
					if (socket !== connection) return;
					controlBuffer.reset();
					shutdownGate?.connectionLost();
					socket = undefined;
				},
				error(_connected, error) {
					if (!opened) {
						reject(error);
						return;
					}
					if (socket !== connection) return;
					controlBuffer.reset();
					shutdownGate?.connectionLost();
					socket = undefined;
				},
			},
		}).catch(error => {
			if (!opened) reject(error);
		});
		try {
			await connecting;
		} catch {
			// The refresh timer retries after the Rust side is listening.
		}
	}


	writer = new LifecycleWriter(
		async () => {
			await connect();
			return socket;
		},
		failedSocket => {
			if (socket === failedSocket) {
				socket = undefined;
				controlBuffer.reset();
				shutdownGate?.connectionLost();
			}
			failedSocket.end();
		},
		() => {
			pi.logger.warn("OMP lifecycle write queue closed");
			close();
		},
	);

	function enqueue(record: Snapshot | Record<string, unknown>): boolean {
		return writer?.enqueue(record) ?? false;
	}
	async function respond(
		type: "ready" | "rejected" | "accepted",
		request: Control,
		snapshot: Snapshot | undefined,
	): Promise<boolean> {
		const queued = enqueue({
			version: 1,
			type,
			request_id: request.request_id,
			session_id: request.session_id,
			session_file: request.session_file,
			cwd: request.cwd,
			seq: request.seq,
			auth,
		});
		if (!queued || type !== "accepted") return queued;
		const currentWriter = writer;
		if (!currentWriter) return false;
		const delivered = await Promise.race([
			currentWriter.drain().then(() => true),
			Bun.sleep(ACCEPTED_DELIVERY_TIMEOUT_MS).then(() => false),
		]);
		if (!delivered) currentWriter.abort();
		return delivered;
	}

	shutdownGate = new ShutdownGate({
		connected: () => !closed && socket !== undefined,
		context: () => currentContext,
		observe: () => {
			if (currentContext) observe(currentContext, true);
			return latestSnapshot;
		},
		respond,
	});

	function isControl(value: unknown): value is Control {
		if (typeof value !== "object" || value === null) return false;
		const record = value as Record<string, unknown>;
		return (
			record.version === 1 &&
			(record.type === "prepare_shutdown" || record.type === "cancel_shutdown" || record.type === "commit_shutdown") &&
			typeof record.request_id === "string" &&
			typeof record.session_id === "string" &&
			Number.isSafeInteger(record.seq) &&
			record.auth === auth &&
			(record.session_file === null || typeof record.session_file === "string") &&
			typeof record.cwd === "string"
		);
	}

	function handleControl(value: unknown): void {
		if (!isControl(value)) {
			close();
			return;
		}
		shutdownGate?.handle(value);
	}

	function receive(data: Uint8Array | string): void {
		const lines = controlBuffer.push(data);
		if (controlBuffer.byteLength() > MAX_RECORD_BYTES * 2) {
			close();
			return;
		}
		for (const line of lines) {
			if (!line || Buffer.byteLength(line) > MAX_RECORD_BYTES) {
				close();
				return;
			}
			try {
				handleControl(JSON.parse(line));
			} catch {
				close();
				return;
			}
		}
	}

	function start(ctx: ExtensionContext): void {
		if (!isRoot(ctx)) return;
		currentContext = ctx;
		if (timerStarted) return;
		timerStarted = true;
		const registry = AgentRegistry.global();
		registryUnsubscribe = registry.onChange(() => {
			if (currentContext && !closed) observe(currentContext);
		});
		ctx.setInterval(() => {
			if (currentContext && !closed) observe(currentContext);
		}, 250);
	}

	function observe(ctx: ExtensionContext, refreshHistory = false): void {
		if (closed || !isRoot(ctx)) return;
		currentContext = ctx;
		const registry = AgentRegistry.global();
		const refs = registry.list();
		const rootId = ctx.agent.id;
		const scopedRefs = refs.filter(ref => isDescendant(refs, rootId, ref.id));
		const rootRef = scopedRefs.find(ref => ref.id === rootId);
		const rootSession = rootRef?.session;
		let unknown = !rootSession;
		let anyBusy = !ctx.isIdle() || ctx.hasPendingMessages();
		let queuedMessages = rootSession?.queuedMessageCount;
		let pendingDeliveries: number | undefined;
		let runningJobs: number | undefined;
		if (rootSession) {
			const rootSnapshot = rootSession.getAsyncJobSnapshot();
			const rootTree = rootSession.getAsyncJobTree();
			if (!rootSnapshot || !rootTree) {
				unknown = true;
			} else {
				pendingDeliveries = pendingDeliveryCount(rootSnapshot);
				runningJobs = rootTree.running.length;
			}
		} else {
			unknown = true;
		}

		let runningSubagents = 0;
		for (const ref of scopedRefs) {
			if (ref.id === rootId) continue;
			if (ref.status === "running") runningSubagents++;
			if (ref.status !== "running" && ref.status !== "idle") continue;
			const session = ref.session;
			if (!session) {
				unknown = true;
				continue;
			}
			if (session.isStreaming || session.queuedMessageCount > 0) anyBusy = true;
			const snapshot = session.getAsyncJobSnapshot();
			if (!snapshot) {
				unknown = true;
				continue;
			}
			queuedMessages = queuedMessages === undefined ? undefined : queuedMessages + session.queuedMessageCount;
			const delivery = pendingDeliveryCount(snapshot);
			pendingDeliveries =
				pendingDeliveries === undefined || delivery === undefined ? undefined : pendingDeliveries + delivery;
		}

		const sessionFile = ctx.sessionManager.getSessionFile() ?? null;
		const sessionId = ctx.sessionManager.getSessionId();
		const historyIdentity = `${sessionId}\u0000${sessionFile ?? ""}\u0000${ctx.cwd}`;
		if (refreshHistory || historyKey !== historyIdentity) {
			historyKey = historyIdentity;
			savedHistory = hasConversationalHistory(sessionFile ?? undefined, ctx.sessionManager);
		}
		const record: Snapshot = {
			version: 1,
			type: "snapshot",
			seq: ++nextSeq,
			auth,
			session_id: sessionId,
			session_file: sessionFile,
			cwd: ctx.cwd,
			saved_history: savedHistory,
			busy: anyBusy ? true : unknown ? null : false,
			queued_messages: unknown ? null : (queuedMessages ?? null),
			running_jobs: unknown ? null : (runningJobs ?? null),
			running_subagents: unknown ? null : runningSubagents,
			pending_deliveries: unknown ? null : (pendingDeliveries ?? null),
		};
		latestSnapshot = record;
		enqueue(record);
	}

	const observeEvent = (_event: unknown, ctx: ExtensionContext): void => {
		if (!isRoot(ctx)) return;
		start(ctx);
		observe(ctx, true);
	};

	pi.on("session_start", observeEvent);
	pi.on("session_switch", observeEvent);
	pi.on("session_tree", observeEvent);
	pi.on("session_branch", observeEvent);
	pi.on("agent_start", observeEvent);
	pi.on("turn_start", observeEvent);
	pi.on("turn_end", observeEvent);
	pi.on("message_end", observeEvent);
	pi.on("tool_execution_end", observeEvent);
	pi.on("agent_end", (event: AgentEndEvent, ctx: ExtensionContext) => {
		if (!isRoot(ctx)) return;
		start(ctx);
		ctx.setTimeout(() => {
			if (!closed) observe(ctx, true);
		}, 0);
		if (event.willContinue || event.awaitingAsyncWork) observe(ctx);
	});
	pi.on("session_shutdown", (_event: SessionShutdownEvent, ctx: ExtensionContext) => {
		if (isRoot(ctx)) close();
	});
}
