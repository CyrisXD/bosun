import { Anchor, BookOpen, Box, FlaskConical, FolderGit2, Gamepad2, Globe, Rocket, Server, Ship, Smartphone, Wrench } from 'lucide-vue-next'
import type { Component } from 'vue'

/** Icons a project can wear, by lucide name. */
export const PROJECT_ICONS: Record<string, Component> = {
  'folder-git-2': FolderGit2,
  box: Box,
  globe: Globe,
  smartphone: Smartphone,
  server: Server,
  rocket: Rocket,
  wrench: Wrench,
  'flask-conical': FlaskConical,
  'book-open': BookOpen,
  'gamepad-2': Gamepad2,
  anchor: Anchor,
  ship: Ship,
}

export function projectIcon(name: string | undefined): Component {
  return PROJECT_ICONS[name ?? ''] ?? FolderGit2
}
