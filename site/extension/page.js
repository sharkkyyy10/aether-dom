// Runs among the page's own scripts. A script that calls form.submit() causes no event, so this makes one.
(() => {
  const send = HTMLFormElement.prototype.submit;
  const tell = EventTarget.prototype.dispatchEvent;
  const Event_ = Event;
  HTMLFormElement.prototype.submit = {
    submit() {
      if (tell.call(this, new Event_("aether:submit", { bubbles: true, cancelable: true }))) send.call(this);
    },
  }.submit;
})();
