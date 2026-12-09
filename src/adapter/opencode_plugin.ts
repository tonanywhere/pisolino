import { LifecycleWriter, type LifecycleSocket } from "./opencode_socket_writer";
import { ShutdownGate, ControlBuffer, type Control, type Snapshot } from "./opencode_shutdown_gate";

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

type RequestOptions = { signal: AbortSignal; throwOnError: true };

type TuiApi = {
	route: { current?: { name?: unknown; params?: { sessionID?: unknown } } };
	client: {
		session: {
			status(input: undefined, options: RequestOptions): Promise<{ data?: unknown }>;
			messages(input: { sessionID: string }, options: RequestOptions): Promise<{ data?: unknown }>;
		};
	};
	event: { on(type: string, handler: () => void): () => void };
	keymap: { dispatchCommand(command: string): void };
	lifecycle: { onDispose(handler: () => void): void };
};

export default {
	id: "pisolino.lifecycle",
	tui,
};

async function tui(api: TuiApi): Promise<void> {
	const configuredSocketPath = Bun.env[SOCKET_ENV];
	const configuredToken = Bun.env[TOKEN_ENV];
	if (!configuredSocketPath || !configuredToken) return;
	const socketPath: string = configuredSocketPath;
	const token: string = configuredToken;

	let closed = false;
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
	let savedHistory = false;
	let interval: ReturnType<typeof setInterval> | undefined;
	const listeners: Array<() => void> = [];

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
			(record.type === "prepare_shutdown" || record.type === "cancel_shutdown" || record.type === "commit_shutdown") &&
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

	function routeSessionID(): string | undefined {
		const route = api.route.current;
		if (route?.name !== "session") return undefined;
		const id = route.params?.sessionID;
		return typeof id === "string" && id.length > 0 ? id : undefined;
	}

	function send(sessionID: string | null, history: boolean, busy: boolean | null): void {
		if (closed) return;
		const record: Snapshot = {
			version: 1,
			major: 1,
			type: "snapshot",
			seq: ++nextSeq,
			auth: token,
			session_id: sessionID,
			cwd: process.cwd(),
			saved_history: history,
			busy,
		};
		latestSnapshot = record;
		enqueue(record);
	}

	async function readBusy(): Promise<boolean | null> {
		try {
			const result = await api.client.session.status(undefined, {
				signal: AbortSignal.timeout(REQUEST_TIMEOUT_MS),
				throwOnError: true,
			});
			const data = result?.data;
			if (typeof data !== "object" || data === null || Array.isArray(data)) return null;
			const statuses = data as Record<string, { type?: unknown } | undefined>;
			return Object.values(statuses).some(
				status => status?.type === "busy" || status?.type === "retry",
			);
		} catch {
			return null;
		}
	}

	async function readSavedHistory(sessionID: string): Promise<boolean> {
		try {
			const result = await api.client.session.messages(
				{ sessionID },
				{ signal: AbortSignal.timeout(REQUEST_TIMEOUT_MS), throwOnError: true },
			);
			const messages = result?.data;
			if (!Array.isArray(messages)) return false;
			let hasUser = false;
			let hasCompletedAssistant = false;
			for (const message of messages as Array<{
				info?: { role?: unknown; time?: { completed?: unknown } };
			}>) {
				if (message?.info?.role === "user") {
					hasUser = true;
				} else if (
					message.info.role === "assistant" &&
					typeof message.info.time?.completed === "number"
				) {
					hasCompletedAssistant = true;
				}
			}
			return hasUser && hasCompletedAssistant;
		} catch {
			return false;
		}
	}

	async function observe(): Promise<void> {
		if (closed) return;
		if (observing) {
			observeAgain = true;
			return;
		}
		observing = true;
		try {
			do {
				observeAgain = false;
				await observeDisplayedSession();
			} while (observeAgain && !closed);
		} catch {
			return;
		} finally {
			observing = false;
		}
	}

	async function observeDisplayedSession(): Promise<void> {
		if (closed) return;
		const sessionID = routeSessionID();
		if (sessionID === undefined) {
			send(null, false, null);
			return;
		}
		const busy = await readBusy();
		if (closed) return;
		if (routeSessionID() !== sessionID) {
			observeAgain = true;
			return;
		}
		if (refreshHistory || historySessionID !== sessionID) {
			historySessionID = sessionID;
			refreshHistory = false;
			savedHistory = await readSavedHistory(sessionID);
			if (closed) return;
			if (routeSessionID() !== sessionID) {
				observeAgain = true;
				return;
			}
		}
		send(sessionID, savedHistory, busy);
	}

	const shutdownContext = {
		shutdown(): void {
			api.keymap.dispatchCommand("app.exit");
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
		"message.updated",
		"session.created",
		"session.updated",
		"session.deleted",
	]) {
		listeners.push(
			api.event.on(type, () => {
				if (type === "message.updated" || type === "session.idle") refreshHistory = true;
				void observe();
			}),
		);
	}
	interval = setInterval(() => void observe(), OBSERVE_INTERVAL_MS);
	api.lifecycle.onDispose(close);
	void observe();
}
