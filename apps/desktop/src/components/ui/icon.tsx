const paths = {
  book: 'M12 6c-3-2-6-2-10-1v14c4-1 7-1 10 1 3-2 6-2 10-1V5c-4-1-7-1-10 1v14',
  screen: 'M5 4h14q3 0 3 3v10q0 3-3 3H5q-3 0-3-3V7q0-3 3-3ZM10 9l5 3-5 3z',
  game: 'M8 6h8c3 0 4 3 5 8l.5 3c.4 3-2.1 3.7-4 1l-2-2.5h-7L6.5 18c-1.9 2.7-4.4 2-4-1l.5-3c1-5 2-8 5-8ZM8 9v4m-2-2h4m5 1h.3m2-2.5h.3',
  search: 'M16 16l5 5 M18 10.5a7.5 7.5 0 1 1-15 0 7.5 7.5 0 1 1 15 0',
  statistics: 'M4 20v-7m5.3 7V7m5.4 13V10m5.3 10V4',
  settings: 'M3 7h8m5 0h5M3 17h3m5 0h10 M16 7a2.5 2.5 0 1 1-5 0 2.5 2.5 0 1 1 5 0 M11 17a2.5 2.5 0 1 1-5 0 2.5 2.5 0 1 1 5 0',
  close: 'M6 6l12 12M18 6 6 18',
  more: 'M5 12h.01M12 12h.01M19 12h.01',
  note: 'M9 18v-1.5c0-2.5-3-3.3-3-7a6 6 0 0 1 12 0c0 3.7-3 4.5-3 7V18z M10 21h4',
  minus: 'M5 12h14', plus: 'M5 12h14M12 5v14', check: 'm4 12 5 5L20 6',
};

export function Icon({name}: {name: keyof typeof paths}) {
  return <svg aria-hidden="true" viewBox="0 0 24 24" width="18" height="18" fill="none"
    stroke="currentColor" strokeWidth={name === 'more' ? 4 : 1.75} strokeLinecap="round" strokeLinejoin="round">
    <path d={paths[name]}/>
  </svg>;
}
