// Somebody closes the window. The page can ask about what they typed first. One
// that can't ask, such as a message that the app can't open, has nothing to lose.
window.mayClose ? mayClose(answer => window.ipc.postMessage(answer)) : window.ipc.postMessage('close');
