// The extension's side of the pipe, through the bridge-client example.
import { spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { BRIDGE_EXE } from "./app.mjs";

export function connectBridge(pipe) {
  const child = spawn(BRIDGE_EXE, [pipe], { stdio: ["pipe", "pipe", "inherit"], windowsHide: true });
  const events = [];
  const waiters = [];
  const exited = new Promise((resolve) => child.once("exit", resolve));
  createInterface({ input: child.stdout }).on("line", (line) => {
    const event = JSON.parse(line);
    events.push(event);
    for (const w of [...waiters]) w.check();
  });
  const send = (command) => child.stdin.write(`${JSON.stringify(command)}\n`);

  /// The next event (after the ones already taken) that `match` accepts.
  let taken = 0;
  const next = (match, what, timeout = 10_000) =>
    new Promise((resolve, reject) => {
      const waiter = {
        check() {
          while (taken < events.length) {
            const event = events[taken++];
            if (match(event)) {
              clearTimeout(timer);
              waiters.splice(waiters.indexOf(waiter), 1);
              resolve(event);
              return;
            }
          }
        },
      };
      const timer = setTimeout(() => {
        waiters.splice(waiters.indexOf(waiter), 1);
        reject(new Error(`bridge: no ${what}; saw ${JSON.stringify(events)}`));
      }, timeout);
      waiters.push(waiter);
      waiter.check();
    });
  const event = (name, timeout) => next((e) => e.event === name, name, timeout);

  /// Sends a request and waits for its reply.
  const request = async (body) => {
    send({ cmd: "request", request: body });
    const { i } = await event("sent");
    return next((e) => e.event === "reply" && e.i === i, `reply to ${body.op}`);
  };

  return {
    events,
    send,
    next,
    event,
    request,
    async close() {
      send({ cmd: "quit" });
      child.stdin.end();
      const timer = setTimeout(() => child.kill(), 3000);
      await exited;
      clearTimeout(timer);
    },
  };
}
