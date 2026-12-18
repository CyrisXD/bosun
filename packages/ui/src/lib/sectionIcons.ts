// The pictures a section's tile can carry, by the name the host keeps (`SideSection.icon`).
import type { SideSection } from '@bosun/client'
import {
  Bot, BookOpen, Briefcase, Clock, Code, FlaskConical, Folder, Gamepad2, Globe, Heart, House, Layers, LayoutGrid, Music, Rocket, ShoppingBag, Sparkles, Star, Users, Wrench,
} from 'lucide-vue-next'
import type { Component } from 'vue'
import { iconOf } from './side'

export const SECTION_ICONS: { id: string; label: string; icon: Component }[] = [
  { id: 'folder', label: 'Folder', icon: Folder },
  { id: 'briefcase', label: 'Work', icon: Briefcase },
  { id: 'house', label: 'Home', icon: House },
  { id: 'bot', label: 'Agent', icon: Bot },
  { id: 'clock', label: 'Clock', icon: Clock },
  { id: 'users', label: 'People', icon: Users },
  { id: 'layout-grid', label: 'Grid', icon: LayoutGrid },
  { id: 'layers', label: 'Layers', icon: Layers },
  { id: 'code', label: 'Code', icon: Code },
  { id: 'rocket', label: 'Rocket', icon: Rocket },
  { id: 'star', label: 'Star', icon: Star },
  { id: 'heart', label: 'Heart', icon: Heart },
  { id: 'sparkles', label: 'Ideas', icon: Sparkles },
  { id: 'flask', label: 'Lab', icon: FlaskConical },
  { id: 'wrench', label: 'Tools', icon: Wrench },
  { id: 'book', label: 'Reading', icon: BookOpen },
  { id: 'globe', label: 'Web', icon: Globe },
  { id: 'shopping', label: 'Shopping', icon: ShoppingBag },
  { id: 'music', label: 'Music', icon: Music },
  { id: 'gamepad', label: 'Games', icon: Gamepad2 },
]

/** The component for a section's tile: its own pick, else one from what lands in it. */
export function sectionIcon(s: SideSection): Component {
  const id = iconOf(s)
  return (SECTION_ICONS.find((i) => i.id === id) ?? SECTION_ICONS.find((i) => i.id === 'layers')!).icon
}
