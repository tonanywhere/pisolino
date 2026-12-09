import { LifecycleWriter, type LifecycleSocket } from "../opencode_socket_writer";
import { ShutdownGate, ControlBuffer, type Control, type Snapshot } from "../opencode_shutdown_gate";

const SOCKET_ENV = "PISOLINO_OPENCODE_SOCKET";
const TOKEN_ENV = "PISOLINO_OPENCODE_AUTH";
const ACCEPTED_DELIVERY_TIMEOUT_MS = 1000;
const OBSERVE_INTERVAL_MS = 250;
const REQUEST_TIMEOUT_MS = 5000;
const MAX_RECORD_BYTES = 64 * 1024;

declare const Bun: {
	env: Record<string, string | undefined>;
	connect(options: {
		unix: string;
		socket: {
			open(socket: LifecycleSocket): void;
			data(socket: LifecycleSocket, data: Uint8Array): void;
			close(): void;
			error(socket: LifecycleSocket, error: unknown): void;
		};
	}): Promise<unknown>;
	sleep(milliseconds: number): Promise<void>;
};

type Message = { type?: unknown; time?: { completed?: unknown } };

type Route = { type?: unknown; sessionID?: unknown };

type V2Context = {
	options?: Readonly<Record<string, unknown>>;
	location?: { directory?: unknown };
	ui: { router: { current(): Route } };
	client: {
		session: {
			active(options: { signal: AbortSignal }): Promise<Record<string, unknown>>;
		};
		message: {
			list(
				input: { sessionID: string; type?: string; order?: "asc" | "desc"; limit?: number },
				options: { signal: AbortSignal },
			): Promise<{ data?: unknown }>;
		};
	};
	data: { on(type: string, handler: () => void): () => void };
	renderer: { readonly isDestroyed?: boolean; destroy(): void };
};

export function routeSessionID(ctx: V2Context): string | undefined {
	const route = ctx.ui.router.current();
	if (route?.type !== "session") return undefined;
	return typeof route.sessionID === "string" && route.sessionID.length > 0 ? route.sessionID : undefined;
}

export function busyFromActive(active: unknown): boolean | null {
	if (typeof active !== "object" || active === null || Array.isArray(active)) return null;
	return Object.keys(active).length > 0;
}

export function savedHistory(users: unknown, assistants: unknown): boolean {
	const hasUser =
		Array.isArray(users) &&
		users.some(message => (message as Message | undefined)?.type === "user");
	const hasCompletedAssistant =
		Array.isArray(assistants) &&
		assistants.some(message => {
			const info = message as Message | undefined;
			return info?.type === "assistant" && typeof info.time?.completed === "number";
		});
	return hasUser && hasCompletedAssistant;
}

export function shutdownRenderer(ctx: V2Context): void {
	if (ctx.renderer.isDestroyed) return;
	ctx.renderer.destroy();
}

export function setupReporter(ctx: V2Context): (() => void) | undefined {
	const options = ctx.options ?? {};
	const socketPath = Bun.env[SOCKET_ENV] ?? options.socket;
	const token = Bun.env[TOKEN_ENV] ?? options.token;
	if (typeof socketPath !== "string" || typeof token !== "string") return undefined;
	return reporter(ctx, socketPath, token);
}

export default {
	id: "pisolino.lifecycle",
	setup: setupReporter,
};

export function reporter(ctx: V2Context, socketPath: string, token: string): () => void {
	let closed = false;
	let shuttingDown = false;
	let nextSeq = 0;
	let socket: LifecycleSocket | undefined;
	let connecting: Promise<void> | undefined;
	const controlBuffer = new ControlBuffer();
	let latestSnapshot: Snapshot | undefined;
	let writer: LifecycleWriter | undefined;
	let shutdownGate: ShutdownGate | undefined;
	let observing = false;
	let observeAgain = false;
	let refreshHistory = true;
	let historySessionID: string | undefined;
	let saved = false;
	let interval: ReturnType<typeof setInterval> | undefined;
	const listeners: Array<() => void> = [];

	function stopped(): boolean {
		return closed || shuttingDown;
	}

	function close(): void {
		if (closed) return;
		closed = true;
		if (interval !== undefined) clearInterval(interval);
		interval = undefined;
		for (const unsubscribe of listeners.splice(0)) unsubscribe();
		controlBuffer.reset();
		shutdownGate?.connectionLost();
		writer?.close();
		const current = socket;
		socket = undefined;
		current?.end();
	}

	async function connect(): Promise<void> {
		if (closed || socket) return;
		if (connecting) return connecting;
		const { promise, resolve, reject } = Promise.withResolvers<void>();
		let opened = false;
		let connection: LifecycleSocket | undefined;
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
			return;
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
			console.error("opencode lifecycle write queue closed");
			close();
		},
	);

	function enqueue(record: Snapshot | Record<string, unknown>): boolean {
		return writer?.enqueue(record) ?? false;
	}

	async function respond(
		type: "ready" | "rejected" | "accepted",
		request: Control,
		_snapshot: Snapshot | undefined,
	): Promise<boolean> {
		const queued = enqueue({
			version: 1,
			type,
			request_id: request.request_id,
			session_id: request.session_id,
			cwd: request.cwd,
			seq: request.seq,
			auth: token,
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

	function isControl(value: unknown): value is Control {
		if (typeof value !== "object" || value === null) return false;
		const record = value as Record<string, unknown>;
		return (
			record.version === 1 &&
			(record.type === "prepare_shutdown" ||
				record.type === "cancel_shutdown" ||
				record.type === "commit_shutdown") &&
			typeof record.request_id === "string" &&
			typeof record.session_id === "string" &&
			Number.isSafeInteger(record.seq) &&
			record.auth === token &&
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

	function currentDirectory(): string {
		const directory = ctx.location?.directory;
		return typeof directory === "string" && directory.length > 0 ? directory : process.cwd();
	}

	function send(sessionID: string | null, history: boolean, busy: boolean | null): void {
		if (stopped()) return;
		const record: Snapshot = {
			version: 1,
			major: 2,
			type: "snapshot",
			seq: ++nextSeq,
			auth: token,
			session_id: sessionID,
			cwd: currentDirectory(),
			saved_history: history,
			busy,
		};
		latestSnapshot = record;
		enqueue(record);
	}

	async function readBusy(): Promise<boolean | null> {
		try {
			const active = await ctx.client.session.active({
				signal: AbortSignal.timeout(REQUEST_TIMEOUT_MS),
			});
			return busyFromActive(active);
		} catch {
			return null;
		}
	}

	async function readSavedHistory(sessionID: string): Promise<boolean | null> {
		try {
			const options = { signal: AbortSignal.timeout(REQUEST_TIMEOUT_MS) };
			const [users, assistants] = await Promise.all([
				ctx.client.message.list({ sessionID, type: "user", limit: 1 }, options),
				ctx.client.message.list(
					{ sessionID, type: "assistant", order: "desc", limit: 20 },
					options,
				),
			]);
			return savedHistory(users?.data, assistants?.data);
		} catch {
			return null;
		}
	}

	async function observe(): Promise<void> {
		if (stopped()) return;
		if (observing) {
			observeAgain = true;
			return;
		}
		observing = true;
		try {
			do {
				observeAgain = false;
				await observeDisplayedSession();
			} while (observeAgain && !stopped());
		} catch {
			return;
		} finally {
			observing = false;
		}
	}

	async function observeDisplayedSession(): Promise<void> {
		if (stopped()) return;
		const sessionID = routeSessionID(ctx);
		if (sessionID === undefined) {
			send(null, false, null);
			return;
		}
		const busy = await readBusy();
		if (stopped()) return;
		if (routeSessionID(ctx) !== sessionID) {
			observeAgain = true;
			return;
		}
		if (refreshHistory || historySessionID !== sessionID) {
			if (historySessionID !== sessionID) saved = false;
			historySessionID = sessionID;
			refreshHistory = false;
			const history = await readSavedHistory(sessionID);
			if (stopped()) return;
			if (routeSessionID(ctx) !== sessionID) {
				refreshHistory = true;
				observeAgain = true;
				return;
			}
			if (history === null) {
				refreshHistory = true;
			} else {
				saved = history;
			}
		}
		send(sessionID, saved, busy);
	}

	const shutdownContext = {
		shutdown(): void {
			shuttingDown = true;
			try {
				shutdownRenderer(ctx);
			} catch (error) {
				shuttingDown = false;
				throw error;
			}
			close();
		},
	};

	shutdownGate = new ShutdownGate({
		connected: () => !closed && socket !== undefined,
		context: () => shutdownContext,
		observe: () => {
			void observe();
			return latestSnapshot;
		},
		respond,
	});

	for (const type of [
		"session.status",
		"session.idle",
		"session.step.ended",
		"session.execution.succeeded",
		"session.execution.failed",
		"session.execution.interrupted",
		"session.message.content.updated",
		"session.created",
		"session.deleted",
	]) {
		listeners.push(
			ctx.data.on(type, () => {
				if (
					type === "session.step.ended" ||
					type === "session.execution.succeeded" ||
					type === "session.execution.failed" ||
					type === "session.execution.interrupted" ||
					type === "session.idle"
				) {
					refreshHistory = true;
				}
				void observe();
			}),
		);
	}
	interval = setInterval(() => void observe(), OBSERVE_INTERVAL_MS);
	void observe();
	return close;
}
