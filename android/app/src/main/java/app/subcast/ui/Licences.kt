package app.subcast.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.subcast.Library
import app.subcast.Screen
import app.subcast.libraries
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

@Composable
fun LicencesScreen() = Column {
    val m = model
    val assets = LocalContext.current.assets
    val all by produceState(emptyList<Library>()) {
        value = withContext(Dispatchers.IO) { libraries(assets.open("licences.json").bufferedReader().use { it.readText() }) }
    }
    Top("Licences")
    LazyColumn(contentPadding = PaddingValues(bottom = 24.dp)) {
        item { Text("SubCast is made with these libraries. Tap one to read its licence.", Modifier.padding(16.dp, 4.dp, 16.dp, 8.dp), color = colors.text2, fontSize = 13.sp) }
        items(all) { l ->
            Column(Modifier.fillMaxWidth().clickable { m.open(Screen.Licence(l)) }.padding(16.dp, 10.dp)) {
                Text(l.name, fontWeight = FontWeight.Medium)
                Text(listOf(l.version, l.licence).filter(String::isNotEmpty).joinToString("  "), color = colors.text2, fontSize = 13.sp)
            }
        }
    }
}

@Composable
fun LicenceScreen(l: Library) = Column {
    // In pieces, because some of Google's texts are too long to lay out at once.
    val pieces = remember(l) { l.texts.flatMap { it.split("\n\n") + "" } }
    Top(l.name.substringAfter(':'))
    LazyColumn(contentPadding = PaddingValues(16.dp, 4.dp, 16.dp, 24.dp)) {
        item {
            Text(l.licence, fontWeight = FontWeight.Medium)
            if (l.url.isNotEmpty()) Text(l.url, Modifier.padding(bottom = 12.dp), color = colors.text3, fontSize = 13.sp)
        }
        items(pieces) { Text(it, Modifier.padding(bottom = 10.dp), color = colors.text2, fontSize = 13.sp) }
    }
}
