importScripts("/worker-part.js");
const channel = new BroadcastChannel("news");
channel.postMessage(`from ${name}`);
postMessage(["start", typeof window, typeof document, typeof localStorage, self instanceof WorkerGlobalScope, self.constructor.name, location.href, location.search, part]);
onmessage = async ({ data }) => {
  if (data.sum) postMessage({ total: data.sum.reduce((a, b) => a + b), date: data.when instanceof Date, map: data.map.get("a"), bytes: data.bytes instanceof Uint8Array, length: data.bytes.length });
  if (data.port) data.port.onmessage = ({ data: text }) => data.port.postMessage(`the worker heard: ${text}`);
  if (data.fail) setTimeout(() => { throw new Error("the worker fails"); });
  if (data.wait) setTimeout(() => postMessage(`waited ${data.wait}`), data.wait);
  if (data.get) postMessage(await (await fetch(data.get)).json());
};
