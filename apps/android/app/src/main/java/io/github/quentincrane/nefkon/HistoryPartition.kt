package io.github.quentincrane.nefkon

/** A batch history action must not put rows whose writes failed onto the
 * opposite stack. Those stay retryable; items no longer in the current
 * album are explicitly unavailable rather than silently blocking older steps. */
internal sealed interface HistoryWrite<out R> {
    data class Applied<R>(val inverse:R):HistoryWrite<R>
    data object Retry:HistoryWrite<Nothing>
    data object Missing:HistoryWrite<Nothing>
}
internal data class HistoryOutcome<T,R>(
    val applied:List<R>,
    val retry:List<T>,
    val missing:Int
)
internal inline fun <T,R> settleHistory(items:List<T>,write:(T)->HistoryWrite<R>):HistoryOutcome<T,R> {
    val applied=mutableListOf<R>()
    val retry=mutableListOf<T>()
    var missing=0
    for(item in items){
        when(val outcome=write(item)){
            is HistoryWrite.Applied->applied+=outcome.inverse
            HistoryWrite.Retry->retry+=item
            HistoryWrite.Missing->missing++
        }
    }
    return HistoryOutcome(applied,retry,missing)
}
/** First original state per identity; later changes in one command must
 * not overwrite its undo origin. Stable order is retained. */
internal inline fun <T,K> firstHistoryStates(entries:List<T>,key:(T)->K):List<T> =
    if(entries.size<2)entries else entries.distinctBy(key)