// Carries sealed envelopes between a browser and a phone. Both sides encrypt with a key that only they
// know, so this worker sees who talks when and how much, and nothing else. It keeps the last envelope for
// each side for ten minutes, because a phone needs a moment to wake up.
import { DurableObject } from "cloudflare:workers";

const MOST_BYTES = 256 * 1024;
const MOST_SOCKETS = 8;
const KEEP_MS = 10 * 60 * 1000;
/** Envelopes one side may send in a minute. */
const MOST_PER_MINUTE = 60;
const other = { browser: "phone", phone: "browser" };

export class Box extends DurableObject {
  constructor(ctx, env) {
    super(ctx, env);
    // Answered without waking this object up.
    ctx.setWebSocketAutoResponse(new WebSocketRequestResponsePair("ping", "pong"));
  }

  async fetch(request) {
    const side = new URL(request.url).searchParams.get("side");
    if (this.ctx.getWebSockets().length >= MOST_SOCKETS) return new Response("too many connections", { status: 429 });
    const { 0: client, 1: server } = new WebSocketPair();
    this.ctx.acceptWebSocket(server, [side]);
    const kept = await this.ctx.storage.get(`to-${side}`);
    if (kept && kept.until > Date.now()) server.send(kept.text);
    return new Response(null, { status: 101, webSocket: client });
  }

  async webSocketMessage(socket, text) {
    const [side] = this.ctx.getTags(socket);
    if (typeof text !== "string" || text.length > MOST_BYTES) return socket.close(1009, "too large");
    const now = Date.now();
    const { from = 0, count = 0 } = socket.deserializeAttachment() ?? {};
    const fresh = now - from > 60_000;
    if (!fresh && count >= MOST_PER_MINUTE) return socket.close(1008, "too many messages");
    socket.serializeAttachment(fresh ? { from: now, count: 1 } : { from, count: count + 1 });
    const to = other[side];
    await this.ctx.storage.put(`to-${to}`, { text, until: now + KEEP_MS });
    await this.ctx.storage.setAlarm(now + KEEP_MS);
    for (const peer of this.ctx.getWebSockets(to)) peer.send(text);
  }

  async webSocketClose(socket) {
    socket.close();
  }

  async alarm() {
    await this.ctx.storage.deleteAll();
  }
}

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    if (url.pathname === "/healthz") return new Response("ok", { headers: { "cache-control": "no-store" } });
    const [, id] = /^\/box\/([0-9a-f]{32})$/.exec(url.pathname) ?? [];
    if (!id || !Object.hasOwn(other, url.searchParams.get("side") ?? "")) return new Response("not found", { status: 404 });
    if (request.headers.get("upgrade") !== "websocket") return new Response("use a WebSocket", { status: 426 });
    return env.BOX.get(env.BOX.idFromName(id)).fetch(request);
  },
};
