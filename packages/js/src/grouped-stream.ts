/** Feed grouped input to either engine without changing its ordinary stream. */
export async function* groupedStream(
  input: ReadableStream<Uint8Array | string>,
  feed: (chunk: string, final?: boolean) => string,
  convert: (input: ReadableStream<string>) => AsyncIterable<string>,
) {
  const decoder = new TextDecoder('utf-8', { ignoreBOM: true })
  const reader = input.getReader()
  try {
    // Read only on demand so early return releases the caller's original stream.
    const grouped = new ReadableStream<string>({
      async pull(controller) {
        while (true) {
          const { value, done } = await reader.read()
          if (done) {
            controller.enqueue(feed(decoder.decode(), true))
            controller.close()
            return
          }
          if (value === '')
            continue
          const text = typeof value === 'string' ? decoder.decode() + value : decoder.decode(value, { stream: true })
          const result = feed(text)
          if (result) {
            controller.enqueue(result)
            return
          }
        }
      },
    }, { highWaterMark: 0 })
    yield* convert(grouped)
  }
  finally {
    reader.releaseLock()
  }
}
