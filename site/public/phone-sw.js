// Wakes the approval page when the paired browser knocks. The call carries no content.
addEventListener("install", () => skipWaiting());
addEventListener("activate", (e) => e.waitUntil(clients.claim()));
addEventListener("push", (e) =>
  e.waitUntil(
    registration.showNotification("Something needs your approval", {
      body: "Open to see what it does.",
      icon: "/icon-192.png",
      tag: "ask",
      requireInteraction: true,
    }),
  ),
);
addEventListener("notificationclick", (e) => {
  e.notification.close();
  const show = async () => {
    const [open] = await clients.matchAll({ type: "window", includeUncontrolled: true });
    if (open && new URL(open.url).pathname.startsWith("/phone")) return open.focus();
    return clients.openWindow("/phone");
  };
  e.waitUntil(show());
});
