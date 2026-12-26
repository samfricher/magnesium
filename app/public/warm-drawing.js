const canvas = new OffscreenCanvas(4, 4);
canvas.getContext("2d").fillRect(0, 0, 2, 2);
canvas.convertToBlob().then(() => postMessage(0), () => postMessage(0));
