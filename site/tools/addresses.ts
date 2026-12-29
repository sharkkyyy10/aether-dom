// Where the relay and the approval page are. Both can be set, to run your own.
export const relay = process.env.VITE_RELAY ?? "wss://aether-relay.shantpaulchanditala.workers.dev";
export const phonePage = process.env.VITE_PHONE ?? "https://aether-dom.shantpaulchanditala.workers.dev/phone";
