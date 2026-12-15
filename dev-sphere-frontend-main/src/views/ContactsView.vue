<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue'
import AppState from '../components/ui/AppState.vue'
import ContactsPageHeader from '../components/contacts/ContactsPageHeader.vue'
import ContactCategoryRail from '../components/contacts/ContactCategoryRail.vue'
import ContactListPanel from '../components/contacts/ContactListPanel.vue'
import ContactDetailPanel from '../components/contacts/ContactDetailPanel.vue'
import AddContactDialog from '../components/contacts/AddContactDialog.vue'
import CreateGroupDialog from '../components/contacts/CreateGroupDialog.vue'
import { useContactStore } from '../stores/contactStore'
import { useContactPreferenceStore } from '../stores/contactPreferenceStore'

const contacts = useContactStore()
const prefs = useContactPreferenceStore()

const showAdd = ref(false)
const showCreateGroup = ref(false)
const narrow = ref(false)

function updateNarrow(): void {
  // Keep the detail card inline on typical desktop widths; overlay it only
  // when the three columns would squeeze the list below a usable measure.
  narrow.value = window.innerWidth <= 1180
}

onMounted(() => {
  prefs.ensureHydrated()
  updateNarrow()
  window.addEventListener('resize', updateNarrow)
  void contacts.loadContacts()
})

onUnmounted(() => {
  window.removeEventListener('resize', updateNarrow)
})

const showDetailDrawer = computed(
  () => narrow.value && Boolean(contacts.selectedUid) && contacts.detailExpanded
)

const hideDetailInline = computed(() => narrow.value)
</script>

<template>
  <section class="contacts-view" data-page="contacts-v1">
    <AppState v-if="contacts.loading && !contacts.contacts.length" status="loading" title="加载联系人" />
    <AppState
      v-else-if="contacts.error && !contacts.contacts.length"
      status="error"
      title="加载失败"
      :description="contacts.error"
      @retry="contacts.loadContacts()"
    />
    <template v-else>
      <ContactsPageHeader @open-add="showAdd = true" @open-group="showCreateGroup = true" />
      <div class="contacts-body">
        <ContactCategoryRail />
        <div class="contacts-main">
          <ContactListPanel />
          <ContactDetailPanel v-if="!hideDetailInline" />
          <ContactDetailPanel
            v-else-if="showDetailDrawer"
            drawer
            @close="contacts.detailExpanded = false"
          />
        </div>
      </div>
    </template>

    <AddContactDialog :open="showAdd" @close="showAdd = false" />
    <CreateGroupDialog :open="showCreateGroup" @close="showCreateGroup = false" />
  </section>
</template>

<style scoped>
.contacts-view {
  display: flex;
  flex-direction: column;
  height: 100%;
  min-height: 0;
  min-width: 0;
  background: #f5f7fa;
}

.contacts-body {
  display: flex;
  flex: 1;
  min-height: 0;
  min-width: 0;
}

.contacts-main {
  position: relative;
  display: flex;
  flex: 1;
  min-width: 0;
  min-height: 0;
}

/* Compact: category filters become a horizontal strip above the list, so the
 * list keeps a usable measure on narrow web viewports. */
@media (max-width: 900px) {
  .contacts-body {
    flex-direction: column;
  }
}
</style>
