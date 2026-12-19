export const isAndroid = /\bAndroid\b/i.test(navigator.userAgent);
if (isAndroid) document.documentElement.dataset.platform = 'android';
