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

    /** Immutable serialized draft. Preparation may run on IO outside the
     * publication gate; the preference mutation is deliberately short. */
    internal data class PreparedDraft(val photoKey:String?,val toml:String?)

    fun prepareDraft(photoKey:String?,recipe:Recipe?):PreparedDraft =
        if(photoKey.isNullOrBlank() || recipe==null)PreparedDraft(null,null)
        else PreparedDraft(photoKey,recipe.encode())

    fun savePreparedDraft(prefs:SharedPreferences,draft:PreparedDraft,synchronous:Boolean=false):Boolean {
        val editor=prefs.edit()
        if(draft.photoKey==null || draft.toml==null)editor.remove(K_DRAFT_KEY).remove(K_DRAFT_TOML)
        else editor.putString(K_DRAFT_KEY,draft.photoKey)
            .putString(K_DRAFT_TOML,draft.toml).putLong(K_SAVED_AT,System.currentTimeMillis())
        return if(synchronous)editor.commit()else{editor.apply();true}
    }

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
