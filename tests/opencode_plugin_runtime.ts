import { strict as assert } from "node:assert";
import { createServer, type Server, type Socket } from "node:net";
import { mkdtemp, rm } from "node:fs/promises";
import { join } from "node:path";
import { tmpdir } from "node:os";
import { ShutdownGate, type Control, type Snapshot, ControlBuffer } from "../src/adapter/opencode_shutdown_gate";
import { LifecycleWriter } from "../src/adapter/opencode_socket_writer";
import {
	busyFromActive,
	reporter as v2Reporter,
	routeSessionID,
	savedHistory,
	shutdownRenderer,
} from "../src/adapter/opencode_plugin_v2/tui";

class ShortWriteSocket {
	readonly chunks: Uint8Array[] = [];
	private first = true;

	write(data: Uint8Array): number {
		if (this.first) {
			this.first = false;
			return 0;
		}
		const count = Math.min(3, data.byteLength);
		this.chunks.push(data.slice(0, count));
		return count;
	}

	end(): void {}
}

const snapshot = (session_id: string | null = "session", cwd = "/tmp/project"): Snapshot => ({
	version: 1,
	major: 1,
	type: "snapshot",
	seq: 1,
	auth: "secret",
	session_id,
	cwd,
	saved_history: true,
	busy: false,
});

const control = (type: Control["type"]): Control => ({
	version: 1,
	type,
	request_id: "request-1",
	session_id: "session",
	seq: 1,
	auth: "secret",
	cwd: "/tmp/project",
});

async function writerRetainsShortWriteSuffix(): Promise<void> {
	const socket = new ShortWriteSocket();
	const writer = new LifecycleWriter(async () => socket);
	assert.equal(writer.enqueue({ type: "snapshot", marker: "x".repeat(80) }), true);
	assert.equal(writer.enqueue({ type: "oversized", marker: "x".repeat(70_000) }), false);
	await writer.drain();
	const wire = new TextDecoder().decode(
		socket.chunks.reduce((all, chunk) => {
			const next = new Uint8Array(all.byteLength + chunk.byteLength);
			next.set(all);
			next.set(chunk, all.byteLength);
			return next;
		}, new Uint8Array()),
	);
	assert.deepEqual(JSON.parse(wire), { type: "snapshot", marker: "x".repeat(80) });
}

async function writerRewindsPartialRecordOnReconnect(): Promise<void> {
	let calls = 0;
	const sent: string[] = [];
	const first = {
		write(data: Uint8Array): number {
			if (++calls === 1) return 3;
			throw new Error("disconnected");
		},
		end(): void {},
	};
	const second = {
		write(data: Uint8Array): number {
			sent.push(new TextDecoder().decode(data));
			return data.byteLength;
		},
		end(): void {},
	};
	let connections = 0;
	const writer = new LifecycleWriter(async () => (++connections === 1 ? first : second));
	writer.enqueue({ type: "snapshot" });
	await writer.drain();
	assert.deepEqual(JSON.parse(sent.join("")), { type: "snapshot" });
	writer.close();
}
async function writerQueueLimitSurvivesReconnect(): Promise<void> {
	const disconnected = Promise.withResolvers<void>();
	let firstWrites = 0;
	let firstWire = "";
	const first = {
		write(data: Uint8Array): number {
			if (++firstWrites === 1) {
				firstWire += new TextDecoder().decode(data.subarray(0, 60_000));
				return 60_000;
			}
			throw new Error("disconnected");
		},
		end(): void {},
	};
	const sent: string[] = [];
	const second = {
		write(data: Uint8Array): number {
			sent.push(new TextDecoder().decode(data));
			return data.byteLength;
		},
		end(): void {},
	};
	let connections = 0;
	const writer = new LifecycleWriter(
		async () => (++connections === 1 ? first : second),
		() => disconnected.resolve(),
	);
	writer.enqueue({ type: "initial", marker: "x".repeat(60_000) });
	await disconnected.promise;
	const followup = { type: "followup", marker: "y".repeat(61_000) };
	assert.equal(writer.enqueue(followup), true);
	assert.equal(writer.enqueue(followup), false);
	assert.equal(writer.enqueue(followup), false);
	await writer.drain();
	assert.ok(firstWire.length > 0);
	const records = sent.join("").trim().split("\n").map(line => JSON.parse(line));
	assert.deepEqual(records.map(record => record.type), ["initial", "followup"]);
	writer.close();
}

async function writerAbortsPartialRecordBeforeReconnect(): Promise<void> {
	const partialWritten = Promise.withResolvers<void>();
	let firstEnded = false;
	let wrotePrefix = false;
	const first = {
		write(data: Uint8Array): number {
			if (!wrotePrefix) {
				wrotePrefix = true;
				partialWritten.resolve();
				return Math.min(4, data.byteLength);
			}
			return firstEnded ? data.byteLength : 0;
		},
		end(): void {
			firstEnded = true;
		},
	};
	let next = "";
	const second = {
		write(data: Uint8Array): number {
			next += new TextDecoder().decode(data);
			return data.byteLength;
		},
		end(): void {},
	};
	let connections = 0;
	const writer = new LifecycleWriter(
		async () => (++connections === 1 ? first : second),
		socket => socket.end(),
	);
	writer.enqueue({ type: "partial", marker: "x".repeat(80) });
	await partialWritten.promise;
	writer.abort();
	assert.equal(firstEnded, true);
	writer.enqueue({ type: "next" });
	await writer.drain();
	assert.deepEqual(JSON.parse(next), { type: "next" });
	writer.close();
}


async function writerFailureRetryYieldsToTimers(): Promise<void> {
	let attempts = 0;
	let timerRan = false;
	const writer = new LifecycleWriter(async () => {
		attempts++;
		return undefined;
	});
	setTimeout(() => {
		timerRan = true;
	}, 0);
	writer.enqueue({ type: "snapshot" });
	await Bun.sleep(10);
	assert.equal(timerRan, true);
	assert.equal(attempts, 1);
	writer.close();
}

async function acceptedCommitWaitsForDelivery(): Promise<void> {
	let shutdowns = 0;
	const delivered = Promise.withResolvers<boolean>();
	const release = () => delivered.resolve(true);
	const responses: string[] = [];
	const context: { shutdown(): void } = { shutdown: () => shutdowns++ };
	const gate = new ShutdownGate({
		connected: () => true,
		context: () => context,
		observe: () => snapshot(),
		respond: async type => {
			responses.push(type);
			if (type === "accepted") return delivered.promise;
			return true;
		},
	});
	gate.handle(control("prepare_shutdown"));
	gate.handle(control("commit_shutdown"));
	await Bun.sleep(10);
	assert.equal(shutdowns, 0);
	release();
	await Bun.sleep(10);
	assert.equal(shutdowns, 1);
	assert.deepEqual(responses, ["ready", "accepted"]);
}

async function acceptedCommitRejectsBusyAfterDelivery(): Promise<void> {
	let current = snapshot();
	let shutdowns = 0;
	const delivered = Promise.withResolvers<boolean>();
	const release = () => delivered.resolve(true);
	const responses: string[] = [];
	const context: { shutdown(): void } = { shutdown: () => shutdowns++ };
	const gate = new ShutdownGate({
		connected: () => true,
		context: () => context,
		observe: () => current,
		respond: async type => {
			responses.push(type);
			return type === "accepted" ? delivered.promise : true;
		},
	});
	gate.handle(control("prepare_shutdown"));
	gate.handle(control("commit_shutdown"));
	await Bun.sleep(10);
	current = { ...current, busy: true };
	release();
	await Bun.sleep(10);
	assert.equal(shutdowns, 0);
	assert.deepEqual(responses, ["ready", "accepted", "rejected"]);
}

async function acceptedCommitRejectsLostHistoryAfterDelivery(): Promise<void> {
	let current = snapshot();
	let shutdowns = 0;
	const delivered = Promise.withResolvers<boolean>();
	const release = () => delivered.resolve(true);
	const responses: string[] = [];
	const context: { shutdown(): void } = { shutdown: () => shutdowns++ };
	const gate = new ShutdownGate({
		connected: () => true,
		context: () => context,
		observe: () => current,
		respond: async type => {
			responses.push(type);
			return type === "accepted" ? delivered.promise : true;
		},
	});
	gate.handle(control("prepare_shutdown"));
	gate.handle(control("commit_shutdown"));
	await Bun.sleep(10);
	current = { ...current, saved_history: false };
	release();
	await Bun.sleep(10);
	assert.equal(shutdowns, 0);
	assert.deepEqual(responses, ["ready", "accepted", "rejected"]);
}

async function acceptedCommitRejectsContextChangeAfterDelivery(): Promise<void> {
	let current = snapshot();
	let shutdowns = 0;
	const delivered = Promise.withResolvers<boolean>();
	const release = () => delivered.resolve(true);
	const responses: string[] = [];
	const oldContext: { shutdown(): void } = { shutdown: () => shutdowns++ };
	const newContext: { shutdown(): void } = { shutdown: () => shutdowns++ };
	let activeContext = oldContext;
	const gate = new ShutdownGate({
		connected: () => true,
		context: () => activeContext,
		observe: () => current,
		respond: async type => {
			responses.push(type);
			return type === "accepted" ? delivered.promise : true;
		},
	});
	gate.handle(control("prepare_shutdown"));
	gate.handle(control("commit_shutdown"));
	await Bun.sleep(10);
	activeContext = newContext;
	release();
	await Bun.sleep(10);
	assert.equal(shutdowns, 0);
	assert.deepEqual(responses, ["ready", "accepted", "rejected"]);
}


function controlBufferResetsAfterConnectionLoss(): void {
	const buffer = new ControlBuffer();
	assert.deepEqual(buffer.push('{"type":"prepare_shutdown"'), []);
	buffer.reset();
	assert.deepEqual(buffer.push('{"type":"cancel_shutdown"}\n'), ['{"type":"cancel_shutdown"}']);
}

function controlBufferJoinsSplitUtf8(): void {
	const buffer = new ControlBuffer();
	const line = JSON.stringify({ type: "prepare_shutdown", cwd: "/tmp/proyéct" });
	const bytes = new TextEncoder().encode(`${line}\n`);
	const split = bytes.indexOf(0xc3) + 1;
	assert.ok(split > 0 && split < bytes.length);
	assert.deepEqual(buffer.push(bytes.subarray(0, split)), []);
	assert.deepEqual(buffer.push(bytes.subarray(split)), [line]);
}

function controlBufferResetFlushesPartialUtf8(): void {
	const buffer = new ControlBuffer();
	const bytes = new TextEncoder().encode("é");
	assert.deepEqual(buffer.push(bytes.subarray(0, 1)), []);
	buffer.reset();
	const line = '{"type":"cancel_shutdown"}\n';
	assert.deepEqual(buffer.push(new TextEncoder().encode(line)), ['{"type":"cancel_shutdown"}']);
}

async function commitCancelInOneReadDoesNotShutdown(): Promise<void> {
	let current = snapshot();
	let connected = true;
	let shutdowns = 0;
	const responses: string[] = [];
	const context: { shutdown(): void } = { shutdown: () => shutdowns++ };
	const gate = new ShutdownGate({
		connected: () => connected,
		context: () => context,
		observe: () => current,
		respond: (type) => {
			responses.push(type);
			return true;
		},
	});
	gate.handle(control("prepare_shutdown"));
	gate.handle(control("commit_shutdown"));
	gate.handle(control("cancel_shutdown"));
	await Bun.sleep(10);
	assert.equal(shutdowns, 0);
	assert.deepEqual(responses, ["ready"]);
}

async function identityChangeRejectsDeferredShutdown(): Promise<void> {
	let current = snapshot();
	let shutdowns = 0;
	const responses: string[] = [];
	const gate = new ShutdownGate({
		connected: () => true,
		context: () => ({ shutdown: () => shutdowns++ }),
		observe: () => current,
		respond: (type) => {
			responses.push(type);
			return true;
		},
	});
	gate.handle(control("prepare_shutdown"));
	current = snapshot("other", "/tmp/moved");
	gate.handle(control("commit_shutdown"));
	await Bun.sleep(10);
	assert.deepEqual(responses, ["ready", "rejected"]);
}

async function connectionLossCancelsDeferredShutdown(): Promise<void> {
	let connected = true;
	let shutdowns = 0;
	const responses: string[] = [];
	const gate = new ShutdownGate({
		connected: () => connected,
		context: () => ({ shutdown: () => shutdowns++ }),
		observe: () => snapshot(),
		respond: (type) => {
			responses.push(type);
			return true;
		},
	});
	gate.handle(control("prepare_shutdown"));
	gate.handle(control("commit_shutdown"));
	connected = false;
	gate.connectionLost();
	await Bun.sleep(10);
	assert.equal(shutdowns, 0);
	assert.deepEqual(responses, ["ready"]);
}

async function acceptedCommitShutsDownAfterFinalValidation(): Promise<void> {
	let shutdowns = 0;
	const context: { shutdown(): void } = { shutdown: () => shutdowns++ };
	const responses: string[] = [];
	const gate = new ShutdownGate({
		connected: () => true,
		context: () => context,
		observe: () => snapshot(),
		respond: (type) => {
			responses.push(type);
			return true;
		},
	});
	gate.handle(control("prepare_shutdown"));
	gate.handle(control("commit_shutdown"));
	await Bun.sleep(10);
	assert.equal(shutdowns, 1);
	assert.deepEqual(responses, ["ready", "accepted"]);
}

async function a_throwing_shutdown_is_reported(): Promise<void> {
	let shutdowns = 0;
	const responses: string[] = [];
	const failures: unknown[][] = [];
	const context: { shutdown(): void } = {
		shutdown: () => {
			shutdowns++;
			throw new Error("boom");
		},
	};
	const originalError = console.error;
	console.error = (...args: unknown[]) => {
		failures.push(args);
	};
	try {
		const gate = new ShutdownGate({
			connected: () => true,
			context: () => context,
			observe: () => snapshot(),
			respond: (type) => {
				responses.push(type);
				return true;
			},
		});
		gate.handle(control("prepare_shutdown"));
		gate.handle(control("commit_shutdown"));
		await Bun.sleep(10);
		assert.equal(shutdowns, 1);
		assert.deepEqual(responses, ["ready", "accepted"]);
		assert.equal(failures.length, 1);
	} finally {
		console.error = originalError;
	}
}

async function nullSessionIDIsNeverEligible(): Promise<void> {
	let shutdowns = 0;
	const responses: string[] = [];
	const gate = new ShutdownGate({
		connected: () => true,
		context: () => ({ shutdown: () => shutdowns++ }),
		observe: () => snapshot(null),
		respond: (type) => {
			responses.push(type);
			return true;
		},
	});
	gate.handle(control("prepare_shutdown"));
	gate.handle(control("commit_shutdown"));
	await Bun.sleep(10);
	assert.equal(shutdowns, 0);
	assert.deepEqual(responses, ["rejected", "rejected"]);
}

async function nullBusyIsNeverEligible(): Promise<void> {
	let shutdowns = 0;
	const responses: string[] = [];
	const gate = new ShutdownGate({
		connected: () => true,
		context: () => ({ shutdown: () => shutdowns++ }),
		observe: () => ({ ...snapshot(), busy: null }),
		respond: (type) => {
			responses.push(type);
			return true;
		},
	});
	gate.handle(control("prepare_shutdown"));
	gate.handle(control("commit_shutdown"));
	await Bun.sleep(10);
	assert.equal(shutdowns, 0);
	assert.deepEqual(responses, ["rejected", "rejected"]);
}

async function savedHistoryFalseIsNeverEligible(): Promise<void> {
	let shutdowns = 0;
	const responses: string[] = [];
	const gate = new ShutdownGate({
		connected: () => true,
		context: () => ({ shutdown: () => shutdowns++ }),
		observe: () => ({ ...snapshot(), saved_history: false }),
		respond: (type) => {
			responses.push(type);
			return true;
		},
	});
	gate.handle(control("prepare_shutdown"));
	gate.handle(control("commit_shutdown"));
	await Bun.sleep(10);
	assert.equal(shutdowns, 0);
	assert.deepEqual(responses, ["rejected", "rejected"]);
}

async function busyTrueIsNeverEligible(): Promise<void> {
	let shutdowns = 0;
	const responses: string[] = [];
	const gate = new ShutdownGate({
		connected: () => true,
		context: () => ({ shutdown: () => shutdowns++ }),
		observe: () => ({ ...snapshot(), busy: true }),
		respond: (type) => {
			responses.push(type);
			return true;
		},
	});
	gate.handle(control("prepare_shutdown"));
	gate.handle(control("commit_shutdown"));
	await Bun.sleep(10);
	assert.equal(shutdowns, 0);
	assert.deepEqual(responses, ["rejected", "rejected"]);
}

async function a_busy_commit_after_ready_is_rejected(): Promise<void> {
	let current = snapshot();
	let shutdowns = 0;
	const responses: string[] = [];
	const context: { shutdown(): void } = { shutdown: () => shutdowns++ };
	const gate = new ShutdownGate({
		connected: () => true,
		context: () => context,
		observe: () => current,
		respond: (type) => {
			responses.push(type);
			return true;
		},
	});
	gate.handle(control("prepare_shutdown"));
	current = { ...current, busy: true };
	gate.handle(control("commit_shutdown"));
	assert.deepEqual(responses, ["ready", "rejected"]);
	await Bun.sleep(10);
	assert.equal(shutdowns, 0);
	assert.deepEqual(responses, ["ready", "rejected"]);
}

async function a_lost_history_commit_after_ready_is_rejected(): Promise<void> {
	let current = snapshot();
	let shutdowns = 0;
	const responses: string[] = [];
	const context: { shutdown(): void } = { shutdown: () => shutdowns++ };
	const gate = new ShutdownGate({
		connected: () => true,
		context: () => context,
		observe: () => current,
		respond: (type) => {
			responses.push(type);
			return true;
		},
	});
	gate.handle(control("prepare_shutdown"));
	current = { ...current, saved_history: false };
	gate.handle(control("commit_shutdown"));
	assert.deepEqual(responses, ["ready", "rejected"]);
	await Bun.sleep(10);
	assert.equal(shutdowns, 0);
	assert.deepEqual(responses, ["ready", "rejected"]);
}

async function a_busy_flip_before_finish_rejects_without_acceptance(): Promise<void> {
	let current = snapshot();
	let shutdowns = 0;
	const responses: string[] = [];
	const context: { shutdown(): void } = { shutdown: () => shutdowns++ };
	const gate = new ShutdownGate({
		connected: () => true,
		context: () => context,
		observe: () => current,
		respond: (type) => {
			responses.push(type);
			return true;
		},
	});
	gate.handle(control("prepare_shutdown"));
	gate.handle(control("commit_shutdown"));
	current = { ...current, busy: true };
	await Bun.sleep(10);
	assert.equal(shutdowns, 0);
	assert.deepEqual(responses, ["ready", "rejected"]);
}

async function a_disconnected_gate_rejects_the_prepare(): Promise<void> {
	let shutdowns = 0;
	const responses: string[] = [];
	const gate = new ShutdownGate({
		connected: () => false,
		context: () => ({ shutdown: () => shutdowns++ }),
		observe: () => snapshot(),
		respond: (type) => {
			responses.push(type);
			return true;
		},
	});
	gate.handle(control("prepare_shutdown"));
	gate.handle(control("commit_shutdown"));
	await Bun.sleep(10);
	assert.equal(shutdowns, 0);
	assert.deepEqual(responses, ["rejected", "rejected"]);
}

type V2Route = { type: string; sessionID?: string };

function v2Context(
	route: V2Route,
	active: Record<string, unknown> = {},
	history: { user: unknown[]; assistant: unknown[] } = { user: [], assistant: [] },
	location?: { directory: string },
) {
	const renderer = {
		isDestroyed: false,
		destroy() {
			renderer.isDestroyed = true;
		},
	};
	return {
		options: {},
		location,
		ui: { router: { current: () => route } },
		client: {
			session: { active: async () => active },
			message: {
				list: async (input: { type?: string }) => ({
					data: input.type === "user" ? history.user : history.assistant,
				}),
			},
		},
		data: { on: () => () => {} },
		renderer,
	};
}

function v2_reports_session_from_router(): void {
	assert.equal(routeSessionID(v2Context({ type: "session", sessionID: "ses_1" })), "ses_1");
}

function v2_home_route_reports_no_session(): void {
	assert.equal(routeSessionID(v2Context({ type: "home" })), undefined);
	assert.equal(routeSessionID(v2Context({ type: "session", sessionID: "" })), undefined);
}

function v2_busy_when_active_has_session(): void {
	assert.equal(busyFromActive({ ses_1: { type: "running" } }), true);
	assert.equal(busyFromActive({}), false);
	assert.equal(busyFromActive({ other: { type: "running" } }), true);
	assert.equal(busyFromActive(undefined), null);
	assert.equal(busyFromActive([]), null);
}

function v2_saved_history_needs_user_and_completed_assistant(): void {
	const completed = { type: "assistant", time: { completed: 1 } };
	const unfinished = { type: "assistant", time: { created: 1 } };
	assert.equal(savedHistory([{ type: "user" }], [completed]), true);
	assert.equal(savedHistory([{ type: "user" }], [unfinished]), false);
	assert.equal(savedHistory([{ type: "user" }], []), false);
	assert.equal(savedHistory([], [completed]), false);
}

function v2_shutdown_calls_renderer_destroy(): void {
	const ctx = v2Context({ type: "session", sessionID: "ses_1" });
	let calls = 0;
	ctx.renderer.destroy = () => {
		calls++;
		ctx.renderer.isDestroyed = true;
	};
	shutdownRenderer(ctx);
	shutdownRenderer(ctx);
	assert.equal(calls, 1);
	assert.equal(ctx.renderer.isDestroyed, true);
}

async function v2_cleanup_closes_socket(): Promise<void> {
	const directory = await mkdtemp(join(tmpdir(), "pisolino-v2-"));
	const socketPath = join(directory, "control.sock");
	const connected = Promise.withResolvers<void>();
	let wasClosed = false;
	const server = createServer(socket => {
		connected.resolve();
		socket.on("close", () => {
			wasClosed = true;
		});
		socket.resume();
	});
	let cleanup: (() => void) | undefined;
	try {
		await listen(server, socketPath);
		cleanup = v2Reporter(v2Context({ type: "home" }), socketPath, "secret");
		await within(connected.promise, "timed out connecting the reporter");
		cleanup();
		await waitFor(() => wasClosed);
	} finally {
		cleanup?.();
		server.close();
		await rm(directory, { recursive: true, force: true });
	}
}

async function within<T>(promise: Promise<T>, message: string): Promise<T> {
	const timeout = Promise.withResolvers<never>();
	const timer = setTimeout(() => timeout.reject(new Error(message)), 3000);
	try {
		return await Promise.race([promise, timeout.promise]);
	} finally {
		clearTimeout(timer);
	}
}

async function listen(server: Server, path: string): Promise<void> {
	const listening = Promise.withResolvers<void>();
	server.listen(path, () => listening.resolve());
	await within(listening.promise, "timed out listening for the reporter");
}

async function waitForRecord(
	records: Array<Record<string, unknown>>,
	predicate: (record: Record<string, unknown>) => boolean,
): Promise<Record<string, unknown>> {
	const deadline = Date.now() + 3000;
	while (Date.now() < deadline) {
		const record = records.find(predicate);
		if (record) return record;
		await Bun.sleep(10);
	}
	throw new Error("timed out waiting for a reporter record");
}

async function waitFor(condition: () => boolean): Promise<void> {
	const deadline = Date.now() + 3000;
	while (Date.now() < deadline) {
		if (condition()) return;
		await Bun.sleep(10);
	}
	throw new Error("timed out waiting for reporter state");
}

function recordReader(server: Server, records: Array<Record<string, unknown>>) {
	const peer = Promise.withResolvers<Socket>();
	server.on("connection", socket => {
		peer.resolve(socket);
		let buffer = "";
		socket.on("data", chunk => {
			buffer += chunk.toString();
			let end = buffer.indexOf("\n");
			while (end >= 0) {
				const line = buffer.slice(0, end);
				buffer = buffer.slice(end + 1);
				if (line) records.push(JSON.parse(line));
				end = buffer.indexOf("\n");
			}
		});
		socket.resume();
	});
	return peer.promise;
}

async function v2_reports_snapshot_fields(): Promise<void> {
	const directory = await mkdtemp(join(tmpdir(), "pisolino-v2-"));
	const socketPath = join(directory, "control.sock");
	const records: Array<Record<string, unknown>> = [];
	const server = createServer();
	let cleanup: (() => void) | undefined;
	try {
		recordReader(server, records);
		await listen(server, socketPath);
		cleanup = v2Reporter(
			v2Context(
				{ type: "session", sessionID: "ses_1" },
				{ ses_1: { type: "running" } },
				{ user: [{ type: "user" }], assistant: [{ type: "assistant", time: { completed: 1 } }] },
				{ directory: "/tmp/project" },
			),
			socketPath,
			"secret",
		);
		const snapshot = await waitForRecord(records, record => record.type === "snapshot");
		assert.equal(snapshot.version, 1);
		assert.equal(snapshot.major, 2);
		assert.equal(snapshot.session_id, "ses_1");
		assert.equal(snapshot.cwd, "/tmp/project");
		assert.equal(snapshot.saved_history, true);
		assert.equal(snapshot.busy, true);
		assert.equal(snapshot.auth, "secret");
		assert.equal(snapshot.seq, 1);
	} finally {
		cleanup?.();
		server.close();
		await rm(directory, { recursive: true, force: true });
	}
}

async function v2_shutdown_control_destroys_renderer(): Promise<void> {
	const directory = await mkdtemp(join(tmpdir(), "pisolino-v2-"));
	const socketPath = join(directory, "control.sock");
	const records: Array<Record<string, unknown>> = [];
	const server = createServer();
	let cleanup: (() => void) | undefined;
	try {
		const peer = recordReader(server, records);
		await listen(server, socketPath);
		const ctx = v2Context(
			{ type: "session", sessionID: "ses_1" },
			{},
			{ user: [{ type: "user" }], assistant: [{ type: "assistant", time: { completed: 1 } }] },
			{ directory: "/tmp/project" },
		);
		cleanup = v2Reporter(ctx, socketPath, "secret");
		const warm = await waitForRecord(
			records,
			record => record.type === "snapshot" && record.busy === false,
		);
		const socket = await within(peer, "timed out connecting the reporter");
		const control = (type: string) =>
			JSON.stringify({
				version: 1,
				type,
				request_id: "request-1",
				session_id: "ses_1",
				seq: warm.seq,
				auth: "secret",
				cwd: "/tmp/project",
			});
		socket.write(`${control("prepare_shutdown")}\n`);
		await waitForRecord(records, record => record.type === "ready");
		socket.write(`${control("commit_shutdown")}\n`);
		await waitForRecord(records, record => record.type === "accepted");
		await waitFor(() => ctx.renderer.isDestroyed);
		assert.equal(ctx.renderer.isDestroyed, true);
	} finally {
		cleanup?.();
		server.close();
		await rm(directory, { recursive: true, force: true });
	}
}

async function v2_destroy_failure_keeps_reporting(): Promise<void> {
	const directory = await mkdtemp(join(tmpdir(), "pisolino-v2-"));
	const socketPath = join(directory, "control.sock");
	const records: Array<Record<string, unknown>> = [];
	const server = createServer();
	let cleanup: (() => void) | undefined;
	const originalError = console.error;
	console.error = () => {};
	try {
		const peer = recordReader(server, records);
		await listen(server, socketPath);
		let destroys = 0;
		const ctx = v2Context(
			{ type: "session", sessionID: "ses_1" },
			{},
			{ user: [{ type: "user" }], assistant: [{ type: "assistant", time: { completed: 1 } }] },
			{ directory: "/tmp/project" },
		);
		ctx.renderer.destroy = () => {
			destroys++;
			throw new Error("boom");
		};
		cleanup = v2Reporter(ctx, socketPath, "secret");
		const warm = await waitForRecord(
			records,
			record => record.type === "snapshot" && record.busy === false,
		);
		const socket = await within(peer, "timed out connecting the reporter");
		const control = (type: string, seq: unknown) =>
			JSON.stringify({
				version: 1,
				type,
				request_id: "request-1",
				session_id: "ses_1",
				seq,
				auth: "secret",
				cwd: "/tmp/project",
			});
		socket.write(`${control("prepare_shutdown", warm.seq)}\n`);
		await waitForRecord(records, record => record.type === "ready");
		socket.write(`${control("commit_shutdown", warm.seq)}\n`);
		await waitForRecord(records, record => record.type === "accepted");
		await waitFor(() => destroys === 1);
		const later = await waitForRecord(
			records,
			record => record.type === "snapshot" && Number(record.seq) > Number(warm.seq),
		);
		socket.write(`${control("prepare_shutdown", later.seq)}\n`);
		await waitFor(() => records.filter(record => record.type === "ready").length >= 2);
		socket.write(`${control("commit_shutdown", later.seq)}\n`);
		await waitFor(() => records.filter(record => record.type === "accepted").length >= 2);
		assert.equal(destroys, 2);
	} finally {
		console.error = originalError;
		cleanup?.();
		server.close();
		await rm(directory, { recursive: true, force: true });
	}
}

async function v2_refresh_during_read_is_not_lost(): Promise<void> {
	const directory = await mkdtemp(join(tmpdir(), "pisolino-v2-"));
	const socketPath = join(directory, "control.sock");
	const records: Array<Record<string, unknown>> = [];
	const server = createServer();
	let cleanup: (() => void) | undefined;
	try {
		recordReader(server, records);
		await listen(server, socketPath);
		const firstRead = Promise.withResolvers<void>();
		const release = Promise.withResolvers<void>();
		let calls = 0;
		let onStep: (() => void) | undefined;
		const ctx = v2Context(
			{ type: "session", sessionID: "ses_1" },
			{},
			{},
			{ directory: "/tmp/project" },
		);
		ctx.data.on = (type: string, handler: () => void) => {
			if (type === "session.step.ended") onStep = handler;
			return () => {};
		};
		ctx.client.message.list = async (input: { type?: string }) => {
			calls++;
			if (calls <= 2) {
				firstRead.resolve();
				await release.promise;
				return { data: [] };
			}
			return {
				data:
					input.type === "user"
						? [{ type: "user" }]
						: [{ type: "assistant", time: { completed: 1 } }],
			};
		};
		cleanup = v2Reporter(ctx, socketPath, "secret");
		await within(firstRead.promise, "timed out reading history");
		onStep?.();
		release.resolve();
		const snapshot = await waitForRecord(
			records,
			record =>
				record.type === "snapshot" &&
				record.session_id === "ses_1" &&
				record.saved_history === true,
		);
		assert.equal(snapshot.saved_history, true);
	} finally {
		cleanup?.();
		server.close();
		await rm(directory, { recursive: true, force: true });
	}
}

async function v2_route_return_rereads_history(): Promise<void> {
	const directory = await mkdtemp(join(tmpdir(), "pisolino-v2-"));
	const socketPath = join(directory, "control.sock");
	const records: Array<Record<string, unknown>> = [];
	const server = createServer();
	let cleanup: (() => void) | undefined;
	try {
		recordReader(server, records);
		await listen(server, socketPath);
		const firstRead = Promise.withResolvers<void>();
		const release = Promise.withResolvers<void>();
		let calls = 0;
		let route: V2Route = { type: "session", sessionID: "ses_a" };
		const ctx = v2Context({ type: "session", sessionID: "ses_a" });
		ctx.ui.router.current = () => route;
		ctx.client.message.list = async (input: { type?: string }) => {
			calls++;
			if (calls <= 2) {
				firstRead.resolve();
				await release.promise;
				return { data: [] };
			}
			return {
				data:
					input.type === "user"
						? [{ type: "user" }]
						: [{ type: "assistant", time: { completed: 1 } }],
			};
		};
		cleanup = v2Reporter(ctx, socketPath, "secret");
		await within(firstRead.promise, "timed out reading history");
		route = { type: "home" };
		release.resolve();
		await waitForRecord(
			records,
			record => record.type === "snapshot" && record.session_id === null,
		);
		route = { type: "session", sessionID: "ses_a" };
		const snapshot = await waitForRecord(
			records,
			record =>
				record.type === "snapshot" &&
				record.session_id === "ses_a" &&
				record.saved_history === true,
		);
		assert.equal(snapshot.saved_history, true);
	} finally {
		cleanup?.();
		server.close();
		await rm(directory, { recursive: true, force: true });
	}
}

async function v2_session_switch_resets_saved_history(): Promise<void> {
	const directory = await mkdtemp(join(tmpdir(), "pisolino-v2-"));
	const socketPath = join(directory, "control.sock");
	const records: Array<Record<string, unknown>> = [];
	const server = createServer();
	let cleanup: (() => void) | undefined;
	try {
		recordReader(server, records);
		await listen(server, socketPath);
		let route: V2Route = { type: "session", sessionID: "ses_a" };
		const ctx = v2Context({ type: "session", sessionID: "ses_a" });
		ctx.ui.router.current = () => route;
		ctx.client.message.list = async (input: { sessionID: string; type?: string }) => {
			if (input.sessionID === "ses_b") throw new Error("boom");
			return {
				data:
					input.type === "user"
						? [{ type: "user" }]
						: [{ type: "assistant", time: { completed: 1 } }],
			};
		};
		cleanup = v2Reporter(ctx, socketPath, "secret");
		const first = await waitForRecord(
			records,
			record => record.type === "snapshot" && record.session_id === "ses_a",
		);
		assert.equal(first.saved_history, true);
		route = { type: "session", sessionID: "ses_b" };
		const second = await waitForRecord(
			records,
			record => record.type === "snapshot" && record.session_id === "ses_b",
		);
		assert.equal(second.saved_history, false);
	} finally {
		cleanup?.();
		server.close();
		await rm(directory, { recursive: true, force: true });
	}
}

await writerRetainsShortWriteSuffix();
await writerRewindsPartialRecordOnReconnect();
await writerQueueLimitSurvivesReconnect();
await writerAbortsPartialRecordBeforeReconnect();
await writerFailureRetryYieldsToTimers();
await acceptedCommitWaitsForDelivery();
await acceptedCommitRejectsBusyAfterDelivery();
await acceptedCommitRejectsLostHistoryAfterDelivery();
await acceptedCommitRejectsContextChangeAfterDelivery();
controlBufferResetsAfterConnectionLoss();
controlBufferJoinsSplitUtf8();
controlBufferResetFlushesPartialUtf8();
await commitCancelInOneReadDoesNotShutdown();
await identityChangeRejectsDeferredShutdown();
await connectionLossCancelsDeferredShutdown();
await acceptedCommitShutsDownAfterFinalValidation();
await a_throwing_shutdown_is_reported();
await nullSessionIDIsNeverEligible();
await nullBusyIsNeverEligible();
await savedHistoryFalseIsNeverEligible();
await busyTrueIsNeverEligible();
await a_busy_commit_after_ready_is_rejected();
await a_lost_history_commit_after_ready_is_rejected();
await a_busy_flip_before_finish_rejects_without_acceptance();
await a_disconnected_gate_rejects_the_prepare();
v2_reports_session_from_router();
v2_home_route_reports_no_session();
v2_busy_when_active_has_session();
v2_saved_history_needs_user_and_completed_assistant();
v2_shutdown_calls_renderer_destroy();
await v2_cleanup_closes_socket();
await v2_reports_snapshot_fields();
await v2_shutdown_control_destroys_renderer();
await v2_destroy_failure_keeps_reporting();
await v2_session_switch_resets_saved_history();
await v2_refresh_during_read_is_not_lost();
await v2_route_return_rereads_history();
console.log("opencode TypeScript runtime boundary tests passed");
