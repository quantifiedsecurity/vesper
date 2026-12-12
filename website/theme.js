(() => {
  let stored;
  try { stored = localStorage.getItem('vesper-theme'); } catch { /* Storage can be blocked. */ }
  const theme = stored === 'dusk' || stored === 'dawn'
    ? stored : matchMedia('(prefers-color-scheme: dark)').matches ? 'dusk' : 'dawn';
  document.documentElement.dataset.vesperTheme = theme;
})();
