const warming = new Worker("/warm-drawing.js");
warming.onmessage = warming.onerror = () => warming.terminate();
setTimeout(() => warming.terminate(), 3000);
