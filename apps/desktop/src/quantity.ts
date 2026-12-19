export function quantity(scaled: string) {
  const whole = scaled.slice(0, -1) || '0';
  return scaled.endsWith('0') ? whole : `${whole}.${scaled.slice(-1)}`;
}
