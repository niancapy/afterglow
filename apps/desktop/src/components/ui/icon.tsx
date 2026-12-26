import { cn } from "cn"

const paths = {
  // 导航与核心业务图标（保留既有 12 个命名）
  book: "M12 6c-3-2-6-2-10-1v14c4-1 7-1 10 1 3-2 6-2 10-1V5c-4-1-7-1-10 1v14",
  screen: "M5 4h14q3 0 3 3v10q0 3-3 3H5q-3 0-3-3V7q0-3 3-3ZM10 9l5 3-5 3z",
  game: "M8 6h8c3 0 4 3 5 8l.5 3c.4 3-2.1 3.7-4 1l-2-2.5h-7L6.5 18c-1.9 2.7-4.4 2-4-1l.5-3c1-5 2-8 5-8ZM8 9v4m-2-2h4m5 1h.3m2-2.5h.3",
  search: "M16 16l5 5 M18 10.5a7.5 7.5 0 1 1-15 0 7.5 7.5 0 1 1 15 0",
  statistics: "M4 20v-7m5.3 7V7m5.4 13V10m5.3 10V4",
  settings: "M3 7h8m5 0h5M3 17h3m5 0h10 M16 7a2.5 2.5 0 1 1-5 0 2.5 2.5 0 1 1 5 0 M11 17a2.5 2.5 0 1 1-5 0 2.5 2.5 0 1 1 5 0",
  close: "M6 6l12 12M18 6 6 18",
  more: "M5 12h.01M12 12h.01M19 12h.01",
  note: "M9 18v-1.5c0-2.5-3-3.3-3-7a6 6 0 0 1 12 0c0 3.7-3 4.5-3 7V18z M10 21h4",
  minus: "M5 12h14",
  plus: "M5 12h14M12 5v14",
  check: "m4 12 5 5L20 6",

  // 窗口与侧栏壳层图标（替代 title-bar.tsx 分散 SVG）
  sidebar: "M4 5.5A1.5 1.5 0 0 1 5.5 4h13A1.5 1.5 0 0 1 20 5.5v13a1.5 1.5 0 0 1-1.5 1.5h-13A1.5 1.5 0 0 1 4 18.5v-13ZM9.5 4v16",
  minimize: "M5.5 12h13",
  maximize: "M5.5 7A1.5 1.5 0 0 1 7 5.5h10A1.5 1.5 0 0 1 18.5 7v10a1.5 1.5 0 0 1-1.5 1.5H7A1.5 1.5 0 0 1 5.5 17V7Z",
  restore: "M8.5 8.5V7A1.5 1.5 0 0 1 10 5.5h7A1.5 1.5 0 0 1 18.5 7v7a1.5 1.5 0 0 1-1.5 1.5h-1.5M5.5 10A1.5 1.5 0 0 1 7 8.5h7A1.5 1.5 0 0 1 15.5 10v7a1.5 1.5 0 0 1-1.5 1.5H7A1.5 1.5 0 0 1 5.5 17v-7Z",

  // 四档布局图标（淘汰 CSS box-shadow 假图标）
  "layout-grid-lg": "M4.5 4.5h6v6h-6z M13.5 4.5h6v6h-6z M4.5 13.5h6v6h-6z M13.5 13.5h6v6h-6z",
  "layout-grid-sm": "M4 4h4v4H4z M10 4h4v4h-4z M16 4h4v4h-4z M4 10h4v4H4z M10 10h4v4h-4z M16 10h4v4h-4z M4 16h4v4H4z M10 16h4v4h-4z M16 16h4v4h-4z",
  "layout-detail": "M4 5.5h4.5v5H4z M11.5 6.5h8.5 M11.5 9.5h6 M4 13.5h4.5v5H4z M11.5 14.5h8.5 M11.5 17.5h6",
  "layout-compact": "M4 6.5h16 M4 12h16 M4 17.5h16",
  grid: "M4.5 4.5h6v6h-6z M13.5 4.5h6v6h-6z M4.5 13.5h6v6h-6z M13.5 13.5h6v6h-6z",

  // 通用方向与状态图标（淘汰 Unicode 箭头/感叹号）
  "chevron-down": "m6 9 6 6 6-6",
  "chevron-left": "m15 18-6-6 6-6",
  "chevron-right": "m9 18 6-6-6-6",
  "arrow-up": "M12 19V5m0 0-5.5 5.5M12 5l5.5 5.5",
  "arrow-up-circle": "M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18ZM12 16V8m0 0-3.5 3.5M12 8l3.5 3.5",
  "arrow-left-right": "M7 16 3 12l4-4M3 12h18M17 8l4 4-4 4",
  refresh: "M20 12a8 8 0 1 1-2.34-5.66L20 8.5M20 4v4.5h-4.5",
  "alert-circle": "M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18ZM12 8v4.5M12 16h.01",
  sliders: "M4 21v-7m0-4V3m8 18v-9m0-4V3m8 18v-5m0-4V3M2 14h4m4-6h4m4 8h4",
  archive: "M3 5.5A1.5 1.5 0 0 1 4.5 4h15A1.5 1.5 0 0 1 21 5.5V8H3V5.5ZM5 8v10.5A1.5 1.5 0 0 0 6.5 20h11a1.5 1.5 0 0 0 1.5-1.5V8M10 12h4",
  trash: "M4 7h16M10 11v6M14 11v6M6 7l1 12.5A1.5 1.5 0 0 0 8.5 21h7a1.5 1.5 0 0 0 1.5-1.5L18 7M9 7V4.5A1.5 1.5 0 0 1 10.5 3h3A1.5 1.5 0 0 1 15 4.5V7",
  calendar: "M5 5h14a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2ZM16 3v4M8 3v4M3 10h18",
  cloud: "M6.5 19h11a4.5 4.5 0 0 0 .9-8.9A6 6 0 0 0 6.9 8.6 4 4 0 0 0 6.5 19Z",
  "external-link": "M14 5h5v5M10 14 19 5M19 14v4a1 1 0 0 1-1 1H6a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1h4",

  // 设置中心、导入导出与主题图标
  palette: "M12 21a9 9 0 0 1 0-18c4.97 0 9 3.58 9 8 0 2.21-1.79 4-4 4h-1.5a1.5 1.5 0 0 0-1.16 2.45c.43.52.66 1.17.66 1.85 0 .94-.76 1.7-1.7 1.7H12ZM7.5 10.5h.01M10.5 7.5h.01M15 7.5h.01M17.5 10.5h.01",
  download: "M12 4v11m0 0-4.5-4.5M12 15l4.5-4.5M4 17v1.5A1.5 1.5 0 0 0 5.5 20h13a1.5 1.5 0 0 0 1.5-1.5V17",
  upload: "M12 15V4m0 0-4.5 4.5M12 4l4.5 4.5M4 17v1.5A1.5 1.5 0 0 0 5.5 20h13a1.5 1.5 0 0 0 1.5-1.5V17",
  "file-spreadsheet": "M6.5 3.5h7.5L19 8.5v11a1.5 1.5 0 0 1-1.5 1.5h-11A1.5 1.5 0 0 1 5 19.5v-14.5A1.5 1.5 0 0 1 6.5 3.5ZM14 3.5V8.5h5M8 12.5h8M8 16h8M11.5 10.5v7.5",
  "book-open": "M12 7a4 4 0 0 0-4-4H3.5v14H8a3 3 0 0 1 4 2.83A3 3 0 0 1 16 17h4.5V3H16a4 4 0 0 0-4 4Zm0 0v12.83",
  globe: "M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18ZM3.6 9h16.8M3.6 15h16.8M12 3a13.5 13.5 0 0 0 0 18M12 3a13.5 13.5 0 0 1 0 18",
  info: "M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18ZM12 16v-4.5M12 8h.01",
  shield: "M12 3 5 6v5.5c0 4.6 3 8.1 7 9.5 4-1.4 7-4.9 7-9.5V6l-7-3Z",
  sparkles: "M12 3l1.6 4.4L18 9l-4.4 1.6L12 15l-1.6-4.4L6 9l4.4-1.6L12 3ZM18.5 15l.7 1.8 1.8.7-1.8.7-.7 1.8-.7-1.8-1.8-.7 1.8-.7.7-1.8ZM5.5 16l.5 1.3 1.3.5-1.3.5-.5 1.3-.5-1.3-1.3-.5 1.3-.5.5-1.3Z",
  folder: "M3.5 7.5A1.5 1.5 0 0 1 5 6h4.5l2 2H19a1.5 1.5 0 0 1 1.5 1.5v8A1.5 1.5 0 0 1 19 19H5a1.5 1.5 0 0 1-1.5-1.5v-10Z",
  copy: "M9 9h10a1.5 1.5 0 0 1 1.5 1.5v9A1.5 1.5 0 0 1 19 21H9a1.5 1.5 0 0 1-1.5-1.5v-9A1.5 1.5 0 0 1 9 9ZM5.5 15H5a1.5 1.5 0 0 1-1.5-1.5v-9A1.5 1.5 0 0 1 5 3h9a1.5 1.5 0 0 1 1.5 1.5v.5",
  sun: "M12 16a4 4 0 1 0 0-8 4 4 0 0 0 0 8ZM12 2.5v2M12 19.5v2M4.93 4.93l1.41 1.41M17.66 17.66l1.41 1.41M2.5 12h2M19.5 12h2M4.93 19.07l1.41-1.41M17.66 6.34l1.41-1.41",
  moon: "M19.5 14.5A7.5 7.5 0 0 1 9.5 4.5a7.5 7.5 0 1 0 10 10Z",
  monitor: "M4 5.5A1.5 1.5 0 0 1 5.5 4h13A1.5 1.5 0 0 1 20 5.5v9a1.5 1.5 0 0 1-1.5 1.5h-13A1.5 1.5 0 0 1 4 14.5v-9ZM8.5 20h7M12 16v4",
} as const

export type IconName = keyof typeof paths

export interface IconProps {
  name: IconName
  size?: number
  strokeWidth?: number
  className?: string
}

export function Icon({ name, size = 18, strokeWidth, className }: IconProps) {
  const defaultStroke = name === "more" ? 3.5 : 1.75
  return (
    <svg
      aria-hidden="true"
      viewBox="0 0 24 24"
      width={size}
      height={size}
      fill="none"
      stroke="currentColor"
      strokeWidth={strokeWidth ?? defaultStroke}
      strokeLinecap="round"
      strokeLinejoin="round"
      className={cn("shrink-0", className)}
    >
      <path d={paths[name]} />
    </svg>
  )
}
