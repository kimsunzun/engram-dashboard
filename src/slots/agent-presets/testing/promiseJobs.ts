// A test checkpoint: resolves once every promise job queued before it, and every job those queue, has run — with no timer fired.
//   A message-channel message is a macrotask, handled only once the microtask queue is empty; a faked setTimeout does not run it.
export function promiseJobs(): Promise<void> {
  return new Promise(resolve => {
    const channel = new MessageChannel()
    channel.port1.onmessage = () => {
      channel.port1.close()
      resolve()
    }
    channel.port2.postMessage(null)
  })
}
