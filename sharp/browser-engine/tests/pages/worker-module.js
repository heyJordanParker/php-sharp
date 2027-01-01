import { half } from "./worker-half.js";
postMessage([half(9), typeof importScripts, import.meta.url]);
