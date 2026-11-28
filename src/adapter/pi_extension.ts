import { statSync } from "node:fs";
import { createConnection, type Socket } from "node:net";
import type { ExtensionAPI, ExtensionContext } from "@earendil-works/pi-coding-agent";
import { LifecycleWriter, type LifecycleSocket } from "./pi_socket_writer.ts";
import { ShutdownGate, ControlBuffer, type Control, type Snapshot } from "./pi_shutdown_gate.ts";

const SOCKET_ENV = "PISOLINO_PI_SOCKET";
const TOKEN_ENV = "PISOLINO_PI_AUTH";
const ACCEPTED_DELIVERY_TIMEOUT_MS = 1000;
const MAX_RECORD_BYTES = 64 * 1024;
const SNAPSHOT_INTERVAL_MS = 250;
const SEQUENCE = Symbol.for("pisolino.pi.seq");

function nextSequence(): number {
	const holder = globalThis as unknown as Record<symbol, number | undefined>;
	const next = (holder[SEQUENCE] ?? 0) + 1;
	holder[SEQUENCE] = next;
	return next;
}

function hasSavedHistory(sessionFile: string | undefined, sessionManager: ExtensionContext["sessionManager"]): boolean {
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

export default function piReporter(pi: ExtensionAPI): void {
	const configuredSocketPath = process.env[SOCKET_ENV];
	const configuredToken = process.env[TOKEN_ENV];
	if (!configuredSocketPath || !configuredToken) return;
	const socketPath: string = configuredSocketPath;
	const token: string = configuredToken;

	let closed = false;
	let connection: Socket | undefined;
	let adapter: LifecycleSocket | undefined;
	let connecting: Promise<LifecycleSocket | undefined> | undefined;
	const controlBuffer = new ControlBuffer();
	let latestSnapshot: Snapshot | undefined;
	let currentContext: ExtensionContext | undefined;
	let timer: ReturnType<typeof setInterval> | undefined;
	let historyKey: string | undefined;
	let savedHistory = false;
	let shutdownGate: ShutdownGate | undefined;
	let writer: LifecycleWriter | undefined;

	function makeAdapter(socket: Socket): LifecycleSocket {
		return {
			write(data: Uint8Array): number {
				if (socket.destroyed || !socket.writable) return -1;
				socket.write(data);
				return data.byteLength;
			},
			end(): void {
				socket.end();
			},
		};
	}

	function dropConnection(): void {
		controlBuffer.reset();
		shutdownGate?.connectionLost();
		connection = undefined;
		adapter = undefined;
	}

	function close(): void {
		if (closed) return;
		closed = true;
		controlBuffer.reset();
		shutdownGate?.connectionLost();
		writer?.close();
		if (timer) clearInterval(timer);
		timer = undefined;
		const current = connection;
		connection = undefined;
		adapter = undefined;
		current?.end();
	}

	async function connect(): Promise<LifecycleSocket | undefined> {
		if (closed) return undefined;
		if (adapter) return adapter;
		if (connecting) return connecting;
		const { promise, resolve, reject } = Promise.withResolvers<LifecycleSocket | undefined>();
		const socket = createConnection({ path: socketPath });
		const current = makeAdapter(socket);
		let opened = false;
		socket.once("connect", () => {
			opened = true;
			if (closed) {
				socket.end();
				resolve(undefined);
				return;
			}
			connection = socket;
			adapter = current;
			controlBuffer.reset();
			resolve(current);
		});
		socket.on("data", (data: Buffer) => {
			if (connection === socket) receive(data);
		});
		socket.on("close", () => {
			if (connection !== socket) return;
			dropConnection();
		});
		socket.on("error", (error: Error) => {
			if (!opened) {
				reject(error);
				return;
			}
			if (connection !== socket) return;
			dropConnection();
		});
		connecting = promise.finally(() => {
			connecting = undefined;
		});
		return connecting;
	}

	writer = new LifecycleWriter(
		async () => connect(),
		failedSocket => {
			if (adapter === failedSocket) {
				const current = connection;
				connection = undefined;
				adapter = undefined;
				controlBuffer.reset();
				shutdownGate?.connectionLost();
				current?.destroy();
			} else {
				failedSocket.end();
			}
		},
		() => {
			console.error("pi lifecycle write queue closed");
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
			auth: token,
		});
		if (!queued || type !== "accepted") return queued;
		const currentWriter = writer;
		if (!currentWriter) return false;
		const { promise: timeout, resolve: expire } = Promise.withResolvers<boolean>();
		const timer = setTimeout(() => expire(false), ACCEPTED_DELIVERY_TIMEOUT_MS);
		const delivered = await Promise.race([
			currentWriter.drain().then(() => true),
			timeout,
		]);
		clearTimeout(timer);
		if (!delivered) currentWriter.abort();
		return delivered;
	}

	shutdownGate = new ShutdownGate({
		connected: () => !closed && connection !== undefined,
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
			record.auth === token &&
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
		currentContext = ctx;
		if (timer || closed) return;
		timer = setInterval(() => {
			if (currentContext && !closed) observe(currentContext);
		}, SNAPSHOT_INTERVAL_MS);
	}

	function observe(ctx: ExtensionContext, refreshHistory = false): void {
		if (closed) return;
		currentContext = ctx;
		let busy: boolean | null;
		try {
			busy = !ctx.isIdle() || ctx.hasPendingMessages();
		} catch {
			busy = null;
		}
		const sessionFile = ctx.sessionManager.getSessionFile() ?? null;
		const sessionId = ctx.sessionManager.getSessionId();
		const historyIdentity = `${sessionId}\u0000${sessionFile ?? ""}\u0000${ctx.cwd}`;
		if (refreshHistory || historyKey !== historyIdentity) {
			historyKey = historyIdentity;
			savedHistory = hasSavedHistory(sessionFile ?? undefined, ctx.sessionManager);
		}
		const record: Snapshot = {
			version: 1,
			type: "snapshot",
			seq: nextSequence(),
			auth: token,
			session_id: sessionId,
			session_file: sessionFile,
			cwd: ctx.cwd,
			saved_history: savedHistory,
			busy,
		};
		latestSnapshot = record;
		enqueue(record);
	}

	const observeEvent = (_event: unknown, ctx: ExtensionContext): void => {
		start(ctx);
		observe(ctx, true);
	};

	pi.on("session_start", observeEvent);
	pi.on("session_tree", observeEvent);
	pi.on("agent_start", observeEvent);
	pi.on("turn_start", observeEvent);
	pi.on("turn_end", observeEvent);
	pi.on("message_end", observeEvent);
	pi.on("tool_execution_end", observeEvent);
	pi.on("agent_end", observeEvent);
	pi.on("agent_settled", observeEvent);
	pi.on("session_shutdown", () => close());
}
