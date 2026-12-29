// The encrypted line between a browser and a phone. The secret travels in the QR code and never reaches the
// relay, so the relay can neither read nor write a message. See docs/phone.md.
import type { Shape } from "./slip.ts";

export type Side = "browser" | "phone";

/** What the browser tells the phone. */
export type ToPhone =
  | { t: "paired" }
  | { t: "ask"; id: string; text: string; mirror?: Shape["Mirror"] | undefined; from: string }
  | { t: "cancel"; id: string }
  | { t: "result"; id: string; outcome: string; notes: string[] }
  /** Somebody turned approvals off in the browser. */
  | { t: "off" }
  | { t: "gone"; why: string };

/** What the phone tells the browser. */
export type ToBrowser =
  | { t: "hello"; key: string; name: string; push?: Push | undefined }
  | { t: "answer"; id: string; sig?: string | undefined }
  | { t: "push"; push: Push };

/** Where to knock when the phone is asleep, and the key that allows it. Made on the phone. */
export interface Push {
  endpoint: string;
  jwk: JsonWebKey;
  key: string;
}

export const RELAY = import.meta.env.VITE_RELAY as string;

const text = new TextEncoder();
type Bytes = Uint8Array<ArrayBuffer>;

export const hex = (bytes: ArrayBuffer | Bytes) =>
  Array.from(new Uint8Array(bytes), (b) => b.toString(16).padStart(2, "0")).join("");
export const unhex = (s: string): Bytes =>
  Uint8Array.from(s.match(/../g) ?? [], (b) => Number.parseInt(b, 16));
export const random = (bytes: number) => hex(crypto.getRandomValues(new Uint8Array(bytes)));
export const base64url = (bytes: ArrayBuffer | Bytes) =>
  btoa(String.fromCharCode(...new Uint8Array(bytes)))
    .replaceAll("+", "-")
    .replaceAll("/", "_")
    .replaceAll("=", "");
export const hash = (s: string) => crypto.subtle.digest("SHA-256", text.encode(s));

export const isSecret = (s: string) => /^[0-9a-f]{64}$/.test(s);

/** Six digits that both screens show. They differ when another phone answered the QR code. */
export async function code(secret: string, key: string): Promise<string> {
  const view = new DataView(await hash(`aether code ${secret} ${key}`));
  return String(view.getUint32(0) % 1_000_000)
    .padStart(6, "0")
    .replace(/(...)/, "$1 ");
}

async function box(secret: string) {
  const [id, key] = await Promise.all([hash(`aether box ${secret}`), hash(`aether key ${secret}`)]);
  return {
    id: hex(id).slice(0, 32),
    key: await crypto.subtle.importKey("raw", key, "AES-GCM", false, ["encrypt", "decrypt"]),
  };
}

export interface Channel<Out> {
  send(message: Out): Promise<void>;
  close(): void;
}

/** Opens the line and keeps it open until `close`. Every message arrives once. */
export function open<Out, In>(
  secret: string,
  side: Side,
  got: (message: In) => void,
  state: (online: boolean) => void = () => {},
  relay = RELAY,
): Channel<Out> {
  const keys = box(secret);
  const seen = new Set<string>();
  const waiting: string[] = [];
  let socket: WebSocket | undefined;
  let closed = false;
  let pause = 500;
  let beat: ReturnType<typeof setInterval> | undefined;
  /** Messages are opened one after the other, so that they arrive in order. */
  let last: Promise<void> = Promise.resolve();

  const receive = async (data: string) => {
    try {
      const { iv, body } = JSON.parse(data) as { iv: string; body: string };
      if (seen.has(iv)) return;
      const { key } = await keys;
      // The sender's side is part of what is authenticated, so a relay cannot send a message back.
      const from = text.encode(side === "phone" ? "browser" : "phone");
      const raw = Uint8Array.from(atob(body), (c) => c.charCodeAt(0));
      const plain = await crypto.subtle.decrypt(
        { name: "AES-GCM", iv: unhex(iv), additionalData: from },
        key,
        raw,
      );
      seen.add(iv);
      if (!closed) got(JSON.parse(new TextDecoder().decode(plain)) as In);
    } catch (e) {
      console.warn("a message could not be opened", e);
    }
  };

  const connect = async () => {
    const { id } = await keys;
    if (closed) return;
    const ws = new WebSocket(`${relay}/box/${id}?side=${side}`);
    socket = ws;
    ws.onopen = () => {
      pause = 500;
      state(true);
      for (const m of waiting.splice(0)) ws.send(m);
    };
    ws.onmessage = ({ data }) => {
      if (data !== "pong") last = last.then(() => receive(String(data)));
    };
    ws.onclose = () => {
      if (closed || socket !== ws) return;
      state(false);
      setTimeout(connect, pause);
      pause = Math.min(pause * 2, 15_000);
    };
    clearInterval(beat);
    // Below the 30 seconds after which a browser puts an idle extension to sleep.
    beat = setInterval(() => ws.readyState === WebSocket.OPEN && ws.send("ping"), 20_000);
  };
  void connect();

  return {
    async send(message) {
      const { key } = await keys;
      const iv = crypto.getRandomValues(new Uint8Array(12));
      const body = new Uint8Array(
        await crypto.subtle.encrypt(
          { name: "AES-GCM", iv, additionalData: text.encode(side) },
          key,
          text.encode(JSON.stringify(message)),
        ),
      );
      let raw = "";
      for (const b of body) raw += String.fromCharCode(b);
      const sealed = JSON.stringify({ iv: hex(iv), body: btoa(raw) });
      if (socket?.readyState === WebSocket.OPEN) socket.send(sealed);
      else waiting.push(sealed);
    },
    close() {
      closed = true;
      clearInterval(beat);
      socket?.close();
    },
  };
}
