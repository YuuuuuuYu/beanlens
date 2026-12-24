package com.shop

data class Item(val name: String, val price: Int, val note: String? = null)

class PriceService {
    private val rate = 2

    fun total(items: List<Item>): Int {
        val prices = items.map { it.price * rate } // break:map
        val picked = prices
            .filter { it > 20 } // break:filter
        val sum = picked.sum() // break:sum
        items.forEach { item ->
            println(item.name) // break:each
        }
        return sum // break:return
    }
}

fun main() {
    val service = PriceService()
    val total = service.total(listOf(Item("키보드", 10), Item("mouse", 20))) // break:call
    println("total $total") // break:end
}
