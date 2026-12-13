<script setup lang="ts">
// A right-click menu for whatever it wraps (one element). Entries with `children` open a submenu.
import { Check, ChevronRight } from 'lucide-vue-next'
import {
  ContextMenuContent, ContextMenuItem, ContextMenuPortal, ContextMenuRoot, ContextMenuSeparator, ContextMenuSub, ContextMenuSubContent, ContextMenuSubTrigger, ContextMenuTrigger,
} from 'reka-ui'
import type { MenuEntry } from '../lib/menu'

defineProps<{ items: MenuEntry[] }>()
const BOX = 'no-drag z-50 min-w-44 max-w-72 rounded-xl border border-border bg-popover p-1 text-[13px] outline-none'
const ITEM = 'flex h-8 cursor-default items-center gap-2 rounded-lg px-2.5 outline-none data-[disabled]:text-faint-foreground data-[highlighted]:bg-accent data-[state=open]:bg-accent'
</script>

<template>
  <ContextMenuRoot>
    <ContextMenuTrigger as-child :disabled="!items.length"><slot /></ContextMenuTrigger>
    <ContextMenuPortal>
      <ContextMenuContent :class="BOX" data-testid="row-menu">
        <template v-for="(e, i) in items" :key="i">
          <ContextMenuSeparator v-if="e.separator" class="mx-1 my-1 h-px bg-border" />
          <ContextMenuSub v-else-if="e.children">
            <ContextMenuSubTrigger :class="ITEM" :data-menu="e.id">
              <span class="min-w-0 flex-1 truncate">{{ e.label }}</span>
              <ChevronRight :size="14" class="shrink-0 text-muted-foreground" />
            </ContextMenuSubTrigger>
            <ContextMenuPortal>
              <ContextMenuSubContent :class="BOX" :side-offset="4" data-testid="row-submenu">
                <template v-for="(c, n) in e.children" :key="n">
                  <ContextMenuSeparator v-if="c.separator" class="mx-1 my-1 h-px bg-border" />
                  <ContextMenuItem v-else :class="[ITEM, c.danger && 'text-destructive', c.inset && 'pl-7']" :disabled="c.disabled" :data-menu="c.id" @select="c.run?.()">
                    <span class="min-w-0 flex-1 truncate">{{ c.label }}</span>
                    <Check v-if="c.checked" :size="14" class="shrink-0 text-muted-foreground" />
                  </ContextMenuItem>
                </template>
              </ContextMenuSubContent>
            </ContextMenuPortal>
          </ContextMenuSub>
          <ContextMenuItem v-else :class="[ITEM, e.danger && 'text-destructive']" :disabled="e.disabled" :data-menu="e.id" @select="e.run?.()">
            <span class="min-w-0 flex-1 truncate">{{ e.label }}</span>
            <Check v-if="e.checked" :size="14" class="shrink-0 text-muted-foreground" />
          </ContextMenuItem>
        </template>
      </ContextMenuContent>
    </ContextMenuPortal>
  </ContextMenuRoot>
</template>
