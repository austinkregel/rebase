import { beforeEach, describe, expect, it, vi } from 'vitest'
import { mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'

vi.mock('@/services/fileService', () => ({ fileService: {} }))

import FileTreeItem from './FileTreeItem.vue'
import { useFilesStore } from '@/stores/files'

describe('a folder that holds more than was listed', () => {
  beforeEach(() => setActivePinia(createPinia()))

  it('says so below what was listed, and only there', async () => {
    const files = useFilesStore()
    files.tree = { c1: { '/srv/many': [{ name: 'a', type: 'file' }] } }
    files.expandedSet('c1').add('/srv/many')
    const row = mount(FileTreeItem, {
      props: { clientId: 'c1', parentPath: '/srv', entry: { name: 'many', type: 'dir' }, depth: 0 },
    })
    expect(row.text()).not.toContain('more in this folder')

    files.truncated = { c1: new Set(['/srv/many']) }
    await row.vm.$nextTick()
    expect(row.text()).toMatch(/many.*a.*more in this folder than could be listed$/s)

    files.collapse('c1', '/srv/many')
    await row.vm.$nextTick()
    expect(row.text()).not.toContain('more in this folder')
  })
})
