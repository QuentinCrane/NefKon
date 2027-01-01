package io.github.quentincrane.nefkon

import android.content.SharedPreferences

/**
 * Process-death and background-resume session state.
 * Stores active photo selection, compare baseline, and any unsaved edit draft
 * bound strictly to the exact photo key (URI + source revision), so a restored
 * draft can never attach to a different photo or modified file.
 */
data class SessionSnapshot(
    val tree: String = "",
    val selectedKey: String = "",
    val baseKey: String = "",
    val draftPhotoKey: String = "",
    val draftToml: String = "",
    val savedAtMs: Long = 0L
) {
    fun draftRecipeFor(photoKey: String): Recipe? {
        if (photoKey.isEmpty() || draftPhotoKey != photoKey || draftToml.isBlank()) return null
        return runCatching { Recipe.parse(draftToml) }.getOrNull()
    }
}

internal object SessionRecovery {
    private const val K_TREE = "session_tree"
    private const val K_SELECTED = "session_selected_key"
    private const val K_BASE = "session_base_key"
    private const val K_DRAFT_KEY = "session_draft_key"
    private const val K_DRAFT_TOML = "session_draft_toml"
    private const val K_SAVED_AT = "session_saved_at"

    fun load(prefs: SharedPreferences): SessionSnapshot = SessionSnapshot(
        tree = prefs.getString(K_TREE, "") ?: "",
        selectedKey = prefs.getString(K_SELECTED, "") ?: "",
        baseKey = prefs.getString(K_BASE, "") ?: "",
        draftPhotoKey = prefs.getString(K_DRAFT_KEY, "") ?: "",
        draftToml = prefs.getString(K_DRAFT_TOML, "") ?: "",
        savedAtMs = prefs.getLong(K_SAVED_AT, 0L)
    )

    fun saveSelection(prefs: SharedPreferences, tree: String?, selectedKey: String?, baseKey: String?) {
        prefs.edit()
            .putString(K_TREE, tree ?: "")
            .putString(K_SELECTED, selectedKey ?: "")
            .putString(K_BASE, baseKey ?: "")
            .putLong(K_SAVED_AT, System.currentTimeMillis())
            .apply()
    }

    fun saveDraft(
        prefs: SharedPreferences,
        photoKey: String?,
        recipe: Recipe?,
        synchronous: Boolean = false
    ) {
        val editor = prefs.edit()
        if (photoKey.isNullOrBlank() || recipe == null) {
            editor.remove(K_DRAFT_KEY).remove(K_DRAFT_TOML)
        } else {
            editor.putString(K_DRAFT_KEY, photoKey)
                .putString(K_DRAFT_TOML, recipe.encode())
                .putLong(K_SAVED_AT, System.currentTimeMillis())
        }
        if (synchronous) editor.commit() else editor.apply()
    }

    fun clearDraft(prefs: SharedPreferences, synchronous: Boolean = false) =
        saveDraft(prefs, null, null, synchronous)

    /**
     * Pure restoration matcher: resolves saved keys against freshly loaded photos
     * so deleted or moved photos never leave dangling UI state.
     */
    fun resolveSelection(
        snapshot: SessionSnapshot,
        currentTree: String?,
        photos: List<Photo>
    ): Pair<Photo?, Photo?> {
        if ((currentTree ?: "") != snapshot.tree || snapshot.selectedKey.isEmpty()) {
            return null to null
        }
        val selected = photos.firstOrNull { it.key == snapshot.selectedKey } ?: return null to null
        val base = snapshot.baseKey.takeIf { it.isNotEmpty() && it != selected.key }
            ?.let { key -> photos.firstOrNull { it.key == key } }
        return selected to base
    }
}
